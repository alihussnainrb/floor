import { BoxIcon, GitBranchIcon, RocketIcon, VariableIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { GithubMark } from '@/components/brand/GithubMark'
import { envLabel, hostOf, prUrl, shortSha, StatusBadge } from '@/components/deploys/shared'
import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { ShowMore, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Deployment } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDeployments, useRepos } from '@/lib/queries'
import { useProjectSlug, useScopedProject } from '@/lib/scope'
import { cn, formatAgo, initials } from '@/lib/utils'


/** Rows shown at first, and added by each press. */
const PAGE = 20

/** Each target's production state: what serves now, and whether the newest attempt failed. */
function liveTargets(all: Deployment[]) {
  const byTarget = new Map<string, Deployment[]>()
  for (const d of all) {
    if (d.environment !== 'production') continue
    const key = `${d.project}/${d.target}`
    byTarget.set(key, [...(byTarget.get(key) ?? []), d])
  }
  return [...byTarget.values()].map((list) => {
    const sorted = [...list].sort((a, b) => b.created_at.localeCompare(a.created_at))
    const live = sorted.find((d) => d.active)
    const newest = sorted[0]!
    return { live, newest, failed: newest.status === 'failed' ? newest : null }
  })
}

function LiveCard({ live, newest, failed }: ReturnType<typeof liveTargets>[number]) {
  const d = live ?? newest
  const href = paths.deploy(d.project, (failed ?? d).id)
  return (
    <div className={cn('flex flex-col gap-1 rounded-xl border bg-card px-4 py-3.5', failed ? 'border-warning-border' : 'border-border')}>
      <div className="flex items-center justify-between gap-2">
        <Link to={href} className="flex min-w-0 items-center gap-2 font-mono font-medium text-heading no-underline">
          <BoxIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
          <span className="truncate">{d.target}</span>
        </Link>
        {failed ? (
          <Badge tone="warning">Last deploy failed</Badge>
        ) : live ? (
          <Badge tone="success">
            <span aria-hidden="true" className="size-1.5 rounded-full bg-success" />
            Live
          </Badge>
        ) : (
          <StatusBadge d={d} />
        )}
      </div>
      <div className="text-[13.5px] text-muted-foreground">
        <span className="capitalize">{d.kind}</span>
        {live ? (
          <>
            {' '}
            · {failed ? 'serving ' : ''}
            <span className="font-mono">{shortSha(live.commit) || 'no commit'}</span>
            {failed ? '' : ` · ${formatAgo(live.ready_at ?? live.created_at)}`}
          </>
        ) : null}
      </div>
      <div className="truncate text-[13.5px]">
        {failed ? (
          <Link to={href}>See why {shortSha(failed.commit) || 'it'} failed</Link>
        ) : live?.url ? (
          <a href={live.url} target="_blank" rel="noreferrer">
            {hostOf(live.url)}
          </a>
        ) : (
          <span className="text-subtle">No address: runs from its triggers</span>
        )}
      </div>
    </div>
  )
}

/** What the Where column says: the address it serves, why it failed, or what took its place. */
function Where({ d, all }: { d: Deployment; all: Deployment[] }) {
  if (d.status === 'failed') return <span className="line-clamp-2 text-destructive" title={d.error ?? undefined}>{d.error ?? 'Failed'}</span>
  if (d.status === 'pending' || d.status === 'deploying') return <span className="text-muted-foreground">Deploying{d.url ? `, then ${hostOf(d.url)}` : ''}</span>
  if (d.status === 'removed') return <span className="text-muted-foreground">{d.pr ? 'Pull request closed' : 'Removed'}</span>
  if (d.status === 'ready' && !d.active && d.environment === 'production') {
    const next = all.find((x) => x.target === d.target && x.environment === 'production' && x.active)
    return <span className="text-muted-foreground">{next?.commit ? <>Replaced by <span className="font-mono">{shortSha(next.commit)}</span></> : 'Replaced'}</span>
  }
  return d.url ? (
    <a href={d.url} target="_blank" rel="noreferrer" className="break-all text-accent-foreground no-underline hover:underline">
      {hostOf(d.url)}
    </a>
  ) : (
    <span className="text-muted-foreground">No address</span>
  )
}

export function DeploysList() {
  const environment = useScopedProject().project?.environment ?? 'production'
  const scoped = useProjectSlug()
  const navigate = useNavigate()
  const deployments = useDeployments(true, scoped)
  const repo = useRepos(!!scoped, scoped).data?.find((r) => r.project === scoped)
  const [query, setQuery] = useState('')
  const [which, setWhich] = useState('all')
  const [limit, setLimit] = useState(PAGE)
  const all = (deployments.data ?? []).filter((d) => !scoped || d.project === scoped)
  const live = liveTargets(all).filter((t) => t.live || t.failed)
  const month = new Date().toISOString().slice(0, 7)
  const thisMonth = all.filter((d) => d.created_at.slice(0, 7) === month).length
  const q = query.trim().toLowerCase()
  const rows = all.filter(
    (d) =>
      (which === 'all' || (which === 'production') === (d.environment === 'production')) &&
      (!q || d.target.toLowerCase().includes(q) || d.commit.toLowerCase().startsWith(q) || d.message.toLowerCase().includes(q)),
  )

  return (
    <>
      <PageHeader
        title="Deploys"
        description={
          <>
            Sites and apps, shipped from GitHub: each push to {environment === 'production' ? <span className="font-mono">main</span> : "this environment's branch"} goes live.
          </>
        }
        actions={
          scoped ? (
            <>
              <Button variant="secondary" asChild>
                <Link to={paths.variables(scoped)} className="no-underline">
                  <VariableIcon />
                  Variables
                </Link>
              </Button>
              <Button variant="secondary" asChild>
                <Link to={paths.projectSettings(scoped)} className="no-underline">
                  <GitBranchIcon />
                  Repository
                </Link>
              </Button>
            </>
          ) : null
        }
      />

      {live.length ? (
        <section aria-labelledby="dl-live" className="flex flex-col gap-2.5">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 id="dl-live" className="m-0 flex items-baseline gap-2.5 text-[14px] font-medium text-heading">
              Live now <span className="text-[13px] font-normal text-muted-foreground">{live.length} {live.length === 1 ? 'target' : 'targets'}</span>
            </h2>
            <span className="text-[13px] text-muted-foreground">
              {thisMonth} {thisMonth === 1 ? 'deploy' : 'deploys'} this month
            </span>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-3">
            {live.map((t) => (
              <LiveCard key={`${t.newest.project}/${t.newest.target}`} {...t} />
            ))}
          </div>
        </section>
      ) : null}

      {deployments.isSuccess && all.length === 0 ? (
        <EmptyState
          icon={RocketIcon}
          title="Nothing deployed yet"
          action={
            scoped && !repo ? (
              <Button asChild>
                <Link to={paths.projectSettings(scoped)} className="no-underline">
                  <GithubMark className="fill-current" />
                  Link a repository
                </Link>
              </Button>
            ) : null
          }
        >
          {repo ? (
            <>
              Push to <span className="font-mono text-[13px]">{repo.production_branch}</span> in {repo.repository} and it builds and goes live here.
            </>
          ) : (
            'Each push to the branch you pick builds your backend, sites and apps, and puts them live.'
          )}{' '}
          Or run <span className="font-mono text-[13px]">floor deploy</span> yourself.
        </EmptyState>
      ) : (
        <Card aria-label="Deployments" className="overflow-hidden">
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-3">
            <SearchInput aria-label="Search deploys" placeholder="Commit, message or target" value={query} onChange={(e) => setQuery(e.target.value)} />
            <ToggleGroup type="single" variant="segment" size="sm" aria-label="Which deploys" value={which} onValueChange={(v) => v && setWhich(v)}>
              <ToggleGroupItem value="all">All</ToggleGroupItem>
              <ToggleGroupItem value="production">{environment === 'production' ? 'Production' : envLabel({ environment: 'production' } as Deployment, environment)}</ToggleGroupItem>
              <ToggleGroupItem value="preview">Previews</ToggleGroupItem>
            </ToggleGroup>
          </div>
          {deployments.isLoadingError ? (
            <LoadError error={deployments.error} what="the deploys" />
          ) : deployments.isPending ? (
            <SkeletonRows />
          ) : rows.length === 0 ? (
            <p className="m-0 p-5 text-[14px] text-subtle">No deploys match.</p>
          ) : (
            <>
              <Table stackBelow={960} stack="lines" className="text-[14px]">
                <TableHeader>
                  <tr>
                    <TableHead>Target</TableHead>
                    <TableHead>Commit</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Where</TableHead>
                    <TableHead className="text-right">When</TableHead>
                  </tr>
                </TableHeader>
                <TableBody>
                  {rows.slice(0, limit).map((d) => {
                    const pr = prUrl(d)
                    return (
                      <TableRow
                        key={d.id}
                        className={cn('cursor-pointer hover:bg-inner', (d.status === 'pending' || d.status === 'deploying') && 'bg-inner')}
                        onClick={(e) => {
                          if ((e.target as HTMLElement).closest('a')) return
                          navigate(paths.deploy(d.project, d.id))
                        }}
                      >
                        <TableCell className="py-3 stacked:flex! stacked:items-baseline stacked:gap-2">
                          <Link to={paths.deploy(d.project, d.id)} className="font-mono font-medium text-heading no-underline">
                            {d.target}
                          </Link>
                          <div className="text-muted-foreground">
                            {d.environment === 'production' ? (
                              envLabel(d, environment)
                            ) : pr ? (
                              <a href={pr} target="_blank" rel="noreferrer" className="text-info no-underline hover:underline">
                                Preview #{d.pr}
                              </a>
                            ) : (
                              envLabel(d, environment)
                            )}
                          </div>
                        </TableCell>
                        <TableCell data-line className="stacked:flex! stacked:gap-2">
                          <span className="flex items-center gap-2">
                            {d.author ? (
                              <span
                                aria-hidden="true"
                                title={d.author}
                                className="flex size-[18px] shrink-0 items-center justify-center rounded-full bg-muted text-[9px] font-medium text-subtle"
                              >
                                {initials(d.author)}
                              </span>
                            ) : null}
                            <span className="font-mono text-heading">{shortSha(d.commit) || '—'}</span>
                          </span>
                          <div className="line-clamp-1 text-muted-foreground">{d.message || 'No message'}</div>
                        </TableCell>
                        <TableCell data-top>
                          <StatusBadge d={d} />
                        </TableCell>
                        <TableCell>
                          <Where d={d} all={all} />
                        </TableCell>
                        <TableCell className="text-right text-muted-foreground tabular-nums">{formatAgo(d.created_at, true)}</TableCell>
                      </TableRow>
                    )
                  })}
                </TableBody>
              </Table>
              <ShowMore shown={Math.min(limit, rows.length)} total={rows.length} step={PAGE} onMore={() => setLimit(limit + PAGE)} />
            </>
          )}
        </Card>
      )}
    </>
  )
}
