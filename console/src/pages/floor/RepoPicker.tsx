import { ExternalLinkIcon, LockIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import { Link } from 'react-router'

import { GithubMark } from '@/components/brand/GithubMark'
import { ProjectDot, envName } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { ScrollArea } from '@/components/ui/scroll-area'
import { SearchInput } from '@/components/ui/search-input'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import type { GithubAccount, GithubRepository } from '@/lib/api'
import { errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useGithubRepositories, useProjects } from '@/lib/queries'
import { cn, formatAgo } from '@/lib/utils'

const row = 'flex min-h-[52px] w-full items-center gap-3 border-b border-divider px-5 py-2.5 text-left last:border-b-0'

/**
 * A repository whose branches already deploy somewhere: shown with each branch and its
 * environment ("main → Street lights", "staging → Street lights · staging"), not picked.
 */
function Taken({ repo }: { repo: GithubRepository }) {
  const projects = useProjects()
  const named = (slug: string) => projects.data?.find((p) => p.slug === slug)
  const root = repo.links[0]?.root ?? ''
  return (
    <li className={row}>
      <ProjectDot slug={root} color={named(root)?.color} size={18} />
      <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3 gap-y-0.5">
        <span className="truncate text-[14px] font-medium text-muted-foreground">{repo.full_name.split('/')[1]}</span>
        <span className="text-[13px] text-subtle">
          {repo.links.map((l, i) => (
            <span key={l.branch}>
              {i > 0 ? ', ' : ''}
              <span className="font-mono text-[12.5px]">{l.branch}</span> deploys to{' '}
              <Link to={paths.project(l.project)} className="font-medium">
                {named(l.root)?.name ?? l.root}
                {l.environment === 'production' ? '' : ` ${envName(l.environment)}`}
              </Link>
            </span>
          ))}
        </span>
      </span>
    </li>
  )
}

/** One account's repositories, newest push first: a click picks one. */
function Repos({ account, search, onPick }: { account: GithubAccount; search: string; onPick: (r: GithubRepository) => void }) {
  const q = search.trim().toLowerCase()
  const shown = account.repositories.filter((r) => !q || r.full_name.toLowerCase().includes(q))
  const free = shown.filter((r) => r.links.length === 0)
  const taken = shown.filter((r) => r.links.length > 0)

  if (account.error) {
    return (
      <p className="m-0 px-5 py-4 text-[14px] text-destructive" role="alert">
        GitHub didn&apos;t list {account.login}&apos;s repositories: {account.error}
      </p>
    )
  }
  if (shown.length === 0) {
    return (
      <p className="m-0 px-5 py-4 text-[14px] text-muted-foreground">
        {q ? `No repository matches “${search.trim()}”.` : `Floor can’t read any of ${account.login}’s repositories yet.`}
      </p>
    )
  }
  return (
    <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[364px]">
      {free.length ? (
        <ul className="m-0 flex list-none flex-col p-0" aria-label={`${account.login}’s repositories`}>
          {free.map((r) => (
            <li key={r.full_name} className="border-b border-divider last:border-b-0">
              <button
                type="button"
                onClick={() => onPick(r)}
                className={cn(row, 'cursor-pointer border-0 bg-transparent hover:bg-active focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring')}
              >
                <GithubMark className="size-[18px]" />
                <span className="flex min-w-0 flex-1 items-center gap-1.5">
                  <span className="truncate text-[14px] font-medium text-ink">{r.full_name.split('/')[1]}</span>
                  {r.private ? (
                    <>
                      <LockIcon className="size-3 shrink-0 text-faint" aria-hidden="true" />
                      <span className="sr-only">, private</span>
                    </>
                  ) : null}
                </span>
                <span className="shrink-0 text-[13px] text-muted-foreground tabular-nums">
                  {r.floor_toml === false ? <span className="text-faint">No floor.toml · </span> : null}
                  {r.pushed_at ? formatAgo(r.pushed_at) : 'Nothing pushed yet'}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {taken.length ? (
        <ul className={cn('m-0 flex list-none flex-col p-0', free.length > 0 && 'border-t border-divider')} aria-label="Already in a project">
          {taken.map((r) => (
            <Taken key={r.full_name} repo={r} />
          ))}
        </ul>
      ) : null}
    </ScrollArea>
  )
}

/**
 * The repositories the Floor GitHub App can read, by account, to link with a click. Repositories
 * whose branches already deploy somewhere are shown with where, and can't be picked here.
 */
export function RepoPicker({ onPick }: { onPick: (r: GithubRepository) => void }) {
  const q = useGithubRepositories()
  const accounts = useMemo(() => q.data?.accounts ?? [], [q.data])
  const [chosen, setChosen] = useState('')
  const [search, setSearch] = useState('')
  const login = accounts.some((a) => a.login === chosen) ? chosen : (accounts[0]?.login ?? '')
  const account = accounts.find((a) => a.login === login)

  if (q.isPending) return <SkeletonRows rows={4} />
  if (q.error) {
    return (
      <div className="flex flex-col items-start gap-3 px-5 py-4">
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {errorMessage(q.error)}
        </p>
        <Button type="button" variant="secondary" size="sm" onClick={() => void q.refetch()}>
          Ask GitHub again
        </Button>
      </div>
    )
  }
  if (!account) {
    return (
      <div className="flex flex-col items-start gap-3 px-5 py-4">
        <p className="m-0 max-w-[560px] text-[14px] text-foreground">
          Add the Floor app to your GitHub organization and choose the repositories it may read. Then come back to this page.
        </p>
        {q.data.install_url ? (
          <Button asChild size="sm" variant="secondary">
            <a href={q.data.install_url} target="_blank" rel="noreferrer">
              <GithubMark />
              Add Floor to GitHub
              <ExternalLinkIcon className="size-3.5" aria-hidden="true" />
            </a>
          </Button>
        ) : null}
      </div>
    )
  }
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 border-b border-divider px-5 py-3">
        {accounts.length > 1 ? (
          <Select
            pill
            aria-label="GitHub account"
            value={login}
            onValueChange={setChosen}
            options={accounts.map((a) => ({ value: a.login, label: `${a.login}${a.kind === 'User' ? ' (personal)' : ''}` }))}
          />
        ) : (
          <span className="mr-1 text-[14px] font-medium text-ink">{login}</span>
        )}
        <SearchInput
          aria-label="Search repositories"
          placeholder="Search repositories…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          // Enter here mustn't make the project.
          onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
        />
      </div>
      <Repos key={account.login} account={account} search={search} onPick={onPick} />
      {account.settings_url || q.data.install_url ? (
        <div className="flex flex-wrap gap-x-5 gap-y-1 border-t border-divider px-5 py-3 text-[13px]">
          {account.settings_url ? (
            <a href={account.settings_url} target="_blank" rel="noreferrer">
              Let Floor see more repositories
            </a>
          ) : null}
          {q.data.install_url ? (
            <a href={q.data.install_url} target="_blank" rel="noreferrer">
              Add another GitHub account
            </a>
          ) : null}
        </div>
      ) : null}
    </>
  )
}
