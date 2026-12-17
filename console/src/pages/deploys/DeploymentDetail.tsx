import { useState } from 'react'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { Link, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { DetailState } from '@/components/layout/DetailState'
import { EnginePanel } from '@/components/deploys/EnginePanel'
import { artifactText, envLabel, hostOf, prUrl, shortSha, StatusBadge } from '@/components/deploys/shared'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { type Deployment, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useScopedProject } from '@/lib/scope'
import { useDeployAction, useDeployment, useRemovePreviews, useTargetDeployments } from '@/lib/queries'
import { formatClock, formatDateTime, formatDuration, formatWhen } from '@/lib/utils'

function Facts({ rows }: { rows: [string, React.ReactNode][] }) {
  return (
    <dl className="m-0 grid grid-cols-[minmax(100px,auto)_1fr] gap-x-3 gap-y-2 text-[14px]">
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
  const environment = useScopedProject().project?.environment ?? 'production'
  const { slug = '', id = '' } = useParams()
  const detail = useDeployment(slug, id)
  useDocumentTitle(detail.data ? `${detail.data.target} deployment` : 'Deployment')
  usePaneCrumb(detail.data ? `${detail.data.target} ${detail.data.commit.slice(0, 7)}`.trim() : undefined)
  const all = useTargetDeployments(detail.data?.target, slug)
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
    <div className="text-[14px] text-muted-foreground">
      <Link to={paths.deploys(slug)} className="text-subtle no-underline">
        Deploys
      </Link>{' '}
      / {d?.target ?? '…'}
      {d ? ` / ${d.environment === 'production' ? 'production' : `preview #${d.pr}`}` : ''}
    </div>
  )
  if (detail.error || !d) {
    return <DetailState crumb={crumb} error={detail.error} what="deployment" back={{ to: paths.deploys(slug), label: 'Back to deploys' }} />
  }

  const same = (all.data ?? []).filter((x) => x.project === d.project && x.target === d.target)
  const history = same
    .filter((x) => x.environment === 'production')
    .sort((a, b) => b.created_at.localeCompare(a.created_at))
  const live = history.find((x) => x.active)
  const rollbackTo = live ? history.find((x) => x.status === 'ready' && !x.active && x.created_at < live.created_at) : null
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

  const status = headline(d)
  return (
    <>
      {crumb}
      <div className="-mt-2 flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="m-0 font-mono text-[28px] font-medium text-heading">{d.target}</h1>
            {status ? <Badge tone="success">{status}</Badge> : <StatusBadge d={d} />}
          </div>
          <div className="mt-0.5 text-subtle">
            {d.kind}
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
                  title: `Remove the old previews of #${d.pr}?`,
                  text: "Previews are gone; this clears one left from before. Its targets stop serving, and its files and containers go.",
                  label: 'Remove previews',
                  run: () => removePreviews.mutateAsync({ slug: d.project, pr: d.pr ?? 0 }),
                })
              }
            >
              Remove previews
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
                ['Environment', pr ? <a key="pr" href={pr} target="_blank" rel="noreferrer">{envLabel(d, environment)}</a> : envLabel(d, environment)],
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
                [d.kind === 'site' ? 'Files' : 'Release', <span key="a" className={d.kind === 'app' ? 'font-mono' : undefined}>{artifactText(d)}</span>],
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
            <CardTitle id="dd-history">History</CardTitle>
          </CardHeader>
          <CardContent>
            {history.length === 0 ? (
              <p className="m-0 text-[14px] text-subtle">Not deployed to production yet.</p>
            ) : (
              <ol className="m-0 list-none p-0 text-[14px]">
                {history.slice(0, 8).map((x) => (
                  <li key={x.id} className="flex items-center justify-between gap-3 border-b border-divider py-2 last:border-b-0">
                    <div className="min-w-0">
                      <Link to={paths.deploy(x.project, x.id)} className="font-mono text-heading no-underline">
                        {shortSha(x.commit) || x.id.slice(0, 8)}
                      </Link>{' '}
                      {x.message}
                    </div>
                    {x.active ? (
                      <span className="font-medium whitespace-nowrap text-success">Live · {formatWhen(x.ready_at ?? x.created_at)}</span>
                    ) : x.status === 'failed' ? (
                      <span className="font-medium whitespace-nowrap text-destructive">Failed · {formatWhen(x.created_at)}</span>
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

      {d.kind === 'app' && d.active && d.environment === 'production' ? <EnginePanel slug={d.project} /> : null}

      <Card aria-labelledby="dd-log">
        <CardHeader>
          <CardTitle id="dd-log">Deploy log</CardTitle>
        </CardHeader>
        <CardContent>
          <ScrollArea className="rounded-lg bg-navy [&>[data-slot=scroll-area-viewport]]:max-h-[420px]">
            <pre className="m-0 px-3.5 py-3 font-mono text-xs leading-[1.8] break-words whitespace-pre-wrap text-[#E4E8E4]">
              {d.events.map((e, i) => (
                <div key={`${e.at}${i}`}>
                  <span className="text-[#8FA0AC]">{formatClock(e.at)}</span>{' '}
                  <span className={e.level === 'error' ? 'text-[#FCA5A5]' : e.level === 'warn' ? 'text-[#FCD34D]' : e.message === 'Ready' ? 'text-[#86EFAC]' : ''}>
                    {e.message}
                  </span>
                </div>
              ))}
            </pre>
          </ScrollArea>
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
