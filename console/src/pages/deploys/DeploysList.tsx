import { useState } from 'react'
import { Link } from 'react-router'

import { envLabel, hostOf, prUrl, shortSha, StatusBadge } from '@/components/deploys/shared'
import { PageHeader } from '@/components/layout/PageHeader'
import { projectColor } from '@/components/ProjectAvatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type Deployment, errorMessage } from '@/lib/api'
import { useDeployments, useProjects } from '@/lib/queries'
import { cn, formatWhen } from '@/lib/utils'

type Tab = 'all' | 'production' | 'preview'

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
  const href = `/deploys/${d.project}/${(failed ?? d).id}`
  return (
    <div className={cn('rounded-xl border bg-white px-4 py-3.5', failed ? 'border-warning-border' : 'border-border')}>
      <div className="flex items-center justify-between gap-2">
        <Link to={href} className="truncate font-mono font-semibold text-heading no-underline">
          {d.target}
        </Link>
        {failed ? (
          <Badge tone="warning">Last deploy failed</Badge>
        ) : live ? (
          <Badge tone="success">Live</Badge>
        ) : (
          <StatusBadge d={d} />
        )}
      </div>
      <div className="text-[13px] text-muted-foreground">
        <span className="font-mono" style={{ color: projectColor(d.project) }}>
          {d.project}
        </span>{' '}
        · {d.kind}
        {live ? (
          <>
            {' '}
            · {failed ? 'serving ' : ''}
            <span className="font-mono">{shortSha(live.commit) || 'no commit'}</span>
            {failed ? '' : ` · ${formatWhen(live.ready_at ?? live.created_at)}`}
          </>
        ) : null}
      </div>
      <div className="mt-1.5 truncate text-[13px]">
        {failed ? (
          <Link to={href}>See why {shortSha(failed.commit) || 'it'} failed</Link>
        ) : live?.url ? (
          <a href={live.url} target="_blank" rel="noreferrer">
            {hostOf(live.url)}
          </a>
        ) : (
          <span className="text-subtle">No hostname: runs from its triggers</span>
        )}
      </div>
    </div>
  )
}

export function DeploysList() {
  const deployments = useDeployments()
  const projects = useProjects()
  const [tab, setTab] = useState<Tab>('all')
  const [project, setProject] = useState('')

  const all = (deployments.data ?? []).filter((d) => !project || d.project === project)
  const live = liveTargets(all).filter((t) => t.live || t.failed)
  const openPreviews = all.filter((d) => d.environment === 'preview' && d.active).length
  const rows = all.filter((d) => tab === 'all' || d.environment === tab)

  const tabButton = (id: Tab, label: React.ReactNode) => (
    <button
      type="button"
      aria-pressed={tab === id}
      onClick={() => setTab(id)}
      className={cn(
        '-mb-px cursor-pointer border-0 border-b-2 bg-transparent px-0 py-2.5 font-[inherit]',
        tab === id
          ? 'border-brand font-bold text-accent-foreground'
          : 'border-transparent font-medium text-subtle hover:text-heading',
      )}
    >
      {label}
    </button>
  )

  return (
    <>
      <PageHeader
        title="Deploys"
        description="Sites, apps and workers shipped from GitHub. A push to the production branch goes live; each pull request gets its own preview."
        actions={
          <Button variant="secondary" asChild>
            <Link to="/deploys/setup" className="no-underline">
              Repos &amp; variables
            </Link>
          </Button>
        }
      />

      {live.length ? (
        <section aria-label="Live now" className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-3">
          {live.map((t) => (
            <LiveCard key={`${t.newest.project}/${t.newest.target}`} {...t} />
          ))}
        </section>
      ) : null}

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div role="group" aria-label="Environments" className="flex flex-[1_1_360px] flex-wrap gap-6 border-b border-border">
          {tabButton('all', 'All')}
          {tabButton('production', 'Production')}
          {tabButton(
            'preview',
            <>
              Previews {openPreviews ? <span className="font-medium text-subtle">{openPreviews} open</span> : null}
            </>,
          )}
        </div>
        <Select
          aria-label="Project"
          value={project}
          onValueChange={setProject}
          className="min-w-40"
          options={[
            { value: '', label: 'All projects' },
            ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
          ]}
        />
      </div>

      <Card aria-label="Deployments" className="overflow-hidden">
        {deployments.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(deployments.error)}</p>
        ) : deployments.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading deployments…</p>
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-[13px] text-subtle">
            {all.length === 0 ? (
              <>
                No deployments yet. <Link to="/deploys/setup">Link a repo</Link> and let its GitHub Actions run{' '}
                <span className="font-mono">floor deploy</span>, or run it yourself.
              </>
            ) : (
              'Nothing here for this filter.'
            )}
          </p>
        ) : (
          <Table stackBelow={960} className="text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>Target</TableHead>
                <TableHead>Environment</TableHead>
                <TableHead>Commit</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Where</TableHead>
                <TableHead>When</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {rows.map((d) => {
                const pr = prUrl(d)
                return (
                  <TableRow key={d.id} className={d.status === 'failed' ? 'bg-[#FFFBFA]' : d.active ? 'bg-[#FBFCFC]' : undefined}>
                    <TableCell className="py-3">
                      <Link to={`/deploys/${d.project}/${d.id}`} className="font-mono font-semibold no-underline">
                        {d.target}
                      </Link>
                      <div className="text-muted-foreground">
                        <span className="font-mono" style={{ color: projectColor(d.project) }}>
                          {d.project}
                        </span>{' '}
                        · {d.kind}
                      </div>
                    </TableCell>
                    <TableCell>
                      {d.environment === 'production' ? (
                        <span className="font-semibold text-heading">Production</span>
                      ) : pr ? (
                        <>
                          Preview{' '}
                          <a href={pr} target="_blank" rel="noreferrer">
                            #{d.pr}
                          </a>
                        </>
                      ) : (
                        envLabel(d)
                      )}
                    </TableCell>
                    <TableCell>
                      {d.commit ? <span className="font-mono">{shortSha(d.commit)} </span> : null}
                      {d.message || <span className="text-muted-foreground">No message</span>}
                      <div className="text-muted-foreground">
                        {[d.author, d.branch].filter(Boolean).join(' · ') || d.created_by}
                      </div>
                    </TableCell>
                    <TableCell>
                      <StatusBadge d={d} />
                      {d.status === 'failed' && d.error ? (
                        <div className="line-clamp-2 text-muted-foreground" title={d.error}>
                          {d.error}
                        </div>
                      ) : null}
                    </TableCell>
                    <TableCell className="break-all">
                      {d.url && d.status !== 'removed' ? (
                        <a href={d.url} target="_blank" rel="noreferrer">
                          {hostOf(d.url)}
                        </a>
                      ) : (
                        <span className="text-muted-foreground">—</span>
                      )}
                    </TableCell>
                    <TableCell className="text-subtle">{formatWhen(d.created_at)}</TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Card>
    </>
  )
}
