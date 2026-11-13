import { useState } from 'react'
import { useDocumentTitle } from '@/lib/media'
import { Link, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { DetailState } from '@/components/layout/DetailState'
import { artifactText, envLabel, hostOf, prUrl, shortSha, StatusBadge } from '@/components/deploys/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { type Deployment, errorMessage } from '@/lib/api'
import { useDeployAction, useDeployment, useProjects, useRemovePreviews, useTargetDeployments } from '@/lib/queries'
import { formatClock, formatDateTime, formatDuration, formatWhen } from '@/lib/utils'

function Facts({ rows }: { rows: [string, React.ReactNode][] }) {
  return (
    <dl className="m-0 grid grid-cols-[minmax(100px,auto)_1fr] gap-x-3 gap-y-2 text-[13px]">
      {rows.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-muted-foreground">{k}</dt>
          <dd className="m-0 break-words text-foreground">{v}</dd>
        </div>
      ))}
    </dl>
  )
}

function headline(d: Deployment) {
  if (d.status === 'ready' && d.active) {
    return d.environment === 'production' ? 'Live in production' : `Live preview #${d.pr}`
  }
  return null
}

export function DeploymentDetail() {
  const { slug = '', id = '' } = useParams()
  const detail = useDeployment(slug, id)
  useDocumentTitle(detail.data ? `${detail.data.target} deployment` : 'Deployment')
  const all = useTargetDeployments(detail.data?.target)
  const projects = useProjects()
  const act = useDeployAction()
  const removePreviews = useRemovePreviews()
  const [confirm, setConfirm] = useState<{
    title: string
    text: string
    run: () => Promise<unknown>
    label: string
    destructive?: boolean
  } | null>(null)

  const d = detail.data
  const crumb = (
    <div className="text-[13px] text-muted-foreground">
      <Link to="/deploys" className="text-subtle no-underline">
        Deploys
      </Link>{' '}
      / {d?.target ?? '…'}
      {d ? ` / ${d.environment === 'production' ? 'production' : `preview #${d.pr}`}` : ''}
    </div>
  )
  if (detail.error || !d) {
    return <DetailState crumb={crumb} error={detail.error} what="deployment" back={{ to: '/deploys', label: 'Back to deploys' }} />
  }

  const same = (all.data ?? []).filter((x) => x.project === d.project && x.target === d.target)
  const history = same
    .filter((x) => x.environment === 'production')
    .sort((a, b) => b.created_at.localeCompare(a.created_at))
  const previews = same.filter((x) => x.environment === 'preview' && x.active)
  const live = history.find((x) => x.active)
  const rollbackTo = live ? history.find((x) => x.status === 'ready' && !x.active && x.created_at < live.created_at) : null
  const projectName = projects.data?.find((p) => p.slug === d.project)?.name ?? d.project
  const pr = prUrl(d)
  const took =
    d.ready_at !== null ? Math.max(1, Math.round((new Date(d.ready_at).getTime() - new Date(d.created_at).getTime()) / 1000)) : null

  const serveAgain = (x: Deployment) =>
    setConfirm({
      title: `Serve ${shortSha(x.commit) || 'this deployment'} again?`,
      text: `${x.target} in production switches back to it straight away${x.kind === 'app' ? '; its container starts first' : ''}.`,
      label: 'Serve again',
      destructive: false,
      run: () => act.mutateAsync({ slug: x.project, id: x.id, action: 'activate' }),
    })
  const promote = (x: Deployment) =>
    setConfirm({
      title: `Promote preview #${x.pr} to production?`,
      text: `Production serves this preview's ${x.kind === 'app' ? 'image' : x.kind === 'site' ? 'files' : 'component'} (${shortSha(x.commit)}).`,
      label: 'Promote',
      destructive: false,
      run: () => act.mutateAsync({ slug: x.project, id: x.id, action: 'promote' }),
    })

  const status = headline(d)
  return (
    <>
      {crumb}
      <div className="-mt-2 flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="m-0 font-mono text-[28px] font-extrabold text-heading">{d.target}</h1>
            {status ? <Badge tone="success">{status}</Badge> : <StatusBadge d={d} />}
          </div>
          <div className="mt-0.5 text-subtle">
            {projectName} · {d.kind}
            {d.repository ? (
              <>
                {' '}
                · from <span className="font-mono">{d.repository}</span>
                {d.branch ? ` ${d.branch}` : ''}
              </>
            ) : null}
          </div>
        </div>
        <div className="flex flex-wrap gap-2.5">
          {d.environment === 'production' && d.active && rollbackTo ? (
            <Button variant="secondary" onClick={() => serveAgain(rollbackTo)}>
              Roll back to {shortSha(rollbackTo.commit) || 'the previous one'}
            </Button>
          ) : null}
          {d.environment === 'production' && !d.active && d.status === 'ready' ? (
            <Button variant="secondary" onClick={() => serveAgain(d)}>
              Serve again
            </Button>
          ) : null}
          {d.environment === 'preview' && d.active ? (
            <Button
              variant="danger-outline"
              onClick={() =>
                setConfirm({
                  title: `Remove the previews of #${d.pr}?`,
                  text: 'Every target of this pull request stops serving; its files and containers go. CI does this when the PR closes.',
                  label: 'Remove previews',
                  run: () => removePreviews.mutateAsync({ slug: d.project, pr: d.pr ?? 0 }),
                })
              }
            >
              Remove previews
            </Button>
          ) : null}
          {d.environment === 'preview' && d.status === 'ready' ? (
            <Button variant="secondary" onClick={() => promote(d)}>
              Promote to production
            </Button>
          ) : null}
          {d.url && d.status === 'ready' && d.active ? (
            <Button asChild>
              <a href={d.url} target="_blank" rel="noreferrer" className="no-underline">
                Open {d.kind === 'site' ? 'site' : d.kind}
              </a>
            </Button>
          ) : null}
        </div>
      </div>

      {act.error ? <Alert tone="danger">{errorMessage(act.error)}</Alert> : null}
      {d.status === 'failed' ? (
        <Alert tone="danger">
          This deploy failed: {d.error ?? 'see the log'}.{live && live.id !== d.id ? ` Production still serves ${shortSha(live.commit)}.` : ''}
        </Alert>
      ) : null}

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(440px,100%),1fr))] gap-4">
        <Card aria-labelledby="dd-what">
          <CardHeader>
            <CardTitle id="dd-what">This deployment</CardTitle>
          </CardHeader>
          <CardContent>
            <Facts
              rows={[
                [
                  d.active ? 'Serving' : 'Served at',
                  d.url ? (
                    <a key="u" href={d.url} target="_blank" rel="noreferrer">
                      {hostOf(d.url)}
                    </a>
                  ) : (
                    'No hostname'
                  ),
                ],
                ['Environment', pr ? <a key="pr" href={pr} target="_blank" rel="noreferrer">{envLabel(d)}</a> : envLabel(d)],
                [
                  'Commit',
                  d.commit ? (
                    <span key="c">
                      <span className="font-mono">{shortSha(d.commit)}</span> {d.message}
                    </span>
                  ) : (
                    d.message || '—'
                  ),
                ],
                ['By', `${d.author || d.created_by}${d.created_by.startsWith('github ') ? ', through GitHub Actions' : ''}`],
                [d.kind === 'site' ? 'Files' : d.kind === 'app' ? 'Image' : 'Worker', <span key="a" className={d.kind === 'app' ? 'font-mono' : undefined}>{artifactText(d)}</span>],
                ['GitHub', d.ci_url ? <a key="ci" href={d.ci_url} target="_blank" rel="noreferrer">The CI run</a> : 'Deployed without CI'],
                [
                  d.ready_at ? 'Ready' : 'Started',
                  `${formatDateTime(d.ready_at ?? d.created_at)}${took !== null ? ` (deployed in ${formatDuration(took)})` : ''}`,
                ],
              ]}
            />
          </CardContent>
        </Card>

        <Card aria-labelledby="dd-history">
          <CardHeader>
            <CardTitle id="dd-history">Production history</CardTitle>
          </CardHeader>
          <CardContent>
            {history.length === 0 ? (
              <p className="m-0 text-[13px] text-subtle">Not deployed to production yet.</p>
            ) : (
              <ol className="m-0 list-none p-0 text-[13px]">
                {history.slice(0, 8).map((x) => (
                  <li key={x.id} className="flex items-center justify-between gap-3 border-b border-divider py-2 last:border-b-0">
                    <div className="min-w-0">
                      <Link to={`/deploys/${x.project}/${x.id}`} className="font-mono text-heading no-underline">
                        {shortSha(x.commit) || x.id.slice(0, 8)}
                      </Link>{' '}
                      {x.message}
                    </div>
                    {x.active ? (
                      <span className="font-semibold whitespace-nowrap text-success">Live · {formatWhen(x.ready_at ?? x.created_at)}</span>
                    ) : x.status === 'failed' ? (
                      <span className="font-semibold whitespace-nowrap text-destructive">Failed · {formatWhen(x.created_at)}</span>
                    ) : x.status === 'ready' ? (
                      <span className="flex items-center gap-2.5 whitespace-nowrap">
                        <span className="text-subtle">{formatWhen(x.created_at)}</span>
                        <Button size="sm" variant="secondary" onClick={() => serveAgain(x)}>
                          Serve again
                        </Button>
                      </span>
                    ) : (
                      <span className="whitespace-nowrap text-subtle">{formatWhen(x.created_at)}</span>
                    )}
                  </li>
                ))}
              </ol>
            )}
          </CardContent>
        </Card>
      </div>

      {previews.length ? (
        <Card aria-labelledby="dd-previews">
          <CardHeader>
            <CardTitle id="dd-previews">Open previews</CardTitle>
          </CardHeader>
          <CardContent className="flex flex-col gap-2.5">
            {previews.map((x) => (
              <div key={x.id} className="flex flex-wrap items-center gap-3 rounded-[10px] border border-divider px-3 py-2.5 text-[13px]">
                <div className="min-w-0 flex-[1_1_360px]">
                  <div className="font-bold text-heading">
                    #{x.pr} {x.message}
                  </div>
                  <div className="text-muted-foreground">
                    <span className="font-mono">{shortSha(x.commit)}</span> · {x.author || x.created_by}
                    {x.url ? (
                      <>
                        {' · '}
                        <a href={x.url} target="_blank" rel="noreferrer">
                          {hostOf(x.url)}
                        </a>
                      </>
                    ) : null}
                  </div>
                </div>
                <StatusBadge d={x} />
                {x.status === 'ready' ? (
                  <Button size="sm" onClick={() => promote(x)}>
                    Promote to production
                  </Button>
                ) : null}
              </div>
            ))}
          </CardContent>
        </Card>
      ) : null}

      <Card aria-labelledby="dd-log">
        <CardHeader>
          <CardTitle id="dd-log">Deploy log</CardTitle>
        </CardHeader>
        <CardContent>
          <pre className="m-0 max-h-[420px] overflow-y-auto rounded-lg bg-navy px-3.5 py-3 font-mono text-xs leading-[1.8] break-words whitespace-pre-wrap text-[#E5EAEE]">
            {d.events.map((e, i) => (
              <div key={`${e.at}${i}`}>
                <span className="text-[#8FA0AC]">{formatClock(e.at)}</span>{' '}
                <span className={e.level === 'error' ? 'text-[#FCA5A5]' : e.level === 'warn' ? 'text-[#FCD34D]' : e.message === 'Ready' ? 'text-[#86EFAC]' : ''}>
                  {e.message}
                </span>
              </div>
            ))}
          </pre>
        </CardContent>
      </Card>

      <ConfirmDialog
        open={!!confirm}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={confirm?.title ?? ''}
        description={confirm?.text ?? ''}
        confirmLabel={confirm?.label ?? 'OK'}
        destructive={confirm?.destructive ?? true}
        onConfirm={() => confirm?.run() ?? Promise.resolve()}
      />
    </>
  )
}
