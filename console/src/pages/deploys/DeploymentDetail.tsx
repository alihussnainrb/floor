import { CheckIcon, CircleIcon, DownloadIcon, ExternalLinkIcon, LoaderCircleIcon, Undo2Icon, XIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { CopyButton } from '@/components/CopyButton'
import { DeployRoles, DeployRolesRail, RollBackRoles } from '@/components/deploys/DeployRoles'
import { EnginePanel } from '@/components/deploys/EnginePanel'
import { artifactText, envLabel, hostOf, kindLabel, prUrl, shortSha, StatusBadge } from '@/components/deploys/shared'
import { deploySteps, type DeployStep } from '@/components/deploys/steps'
import { DetailState } from '@/components/layout/DetailState'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ScrollArea } from '@/components/ui/scroll-area'
import { type Deployment, type DeploymentDetail as Detail, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useDeployAction, useDeployment, useRemovePreviews, useTargetDeployments } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, formatAgo, formatClock, formatDuration, formatWhen, whenIn } from '@/lib/utils'

const running = (d: Deployment) => d.status === 'pending' || d.status === 'deploying'

function StepMark({ state }: { state: DeployStep['state'] }) {
  const ring = 'flex size-[18px] shrink-0 items-center justify-center rounded-full border-[1.5px]'
  switch (state) {
    case 'done':
      return (
        <span className={cn(ring, 'border-success text-success')}>
          <CheckIcon className="size-2.5" strokeWidth={3} aria-label="Done" />
        </span>
      )
    case 'failed':
      return (
        <span className={cn(ring, 'border-destructive text-destructive')}>
          <XIcon className="size-2.5" strokeWidth={3} aria-label="Failed" />
        </span>
      )
    case 'now':
      return (
        <LoaderCircleIcon
          className="size-[18px] shrink-0 animate-spin text-heading motion-reduce:animate-none"
          strokeWidth={2}
          aria-label="Running"
        />
      )
    default:
      return <CircleIcon className="size-[18px] shrink-0 text-faint" strokeWidth={1.75} aria-label="Not reached" />
  }
}

function Steps({ d, live }: { d: Detail; live?: Deployment }) {
  const steps = deploySteps(d)
  const kept = live && live.id !== d.id ? shortSha(live.commit) : null
  const aside = running(d)
    ? kept && `${kept} serves until this passes`
    : d.status === 'failed'
      ? kept && `${kept} is still serving`
      : d.ready_at && `Took ${formatDuration(Math.max(1, (Date.parse(d.ready_at) - Date.parse(d.created_at)) / 1000))}`
  return (
    <Card aria-labelledby="dd-steps" className="gap-0 p-0">
      <div className="flex items-center justify-between gap-3 border-b border-divider px-4 py-3">
        <h2 id="dd-steps" className="m-0 text-[14px] font-medium text-heading">
          Steps
        </h2>
        {aside ? <span className="text-[13.5px] text-muted-foreground">{aside}</span> : null}
      </div>
      <ol className="m-0 flex list-none flex-col gap-3.5 px-4 py-4 text-[14px]">
        {steps.map((s) => (
          <li key={s.text} className="flex items-start gap-3">
            <span className="mt-px flex">
              <StepMark state={s.state} />
            </span>
            <span
              className={cn(
                'min-w-0 flex-1 [overflow-wrap:anywhere]',
                s.state === 'next' ? 'text-faint' : 'text-heading',
                s.state === 'now' && 'font-medium',
              )}
            >
              {s.text}
              {s.code ? (
                <>
                  {' '}
                  <span className="font-mono text-[13px]">{s.code}</span>
                </>
              ) : null}
              {s.note ? <span className="mt-0.5 block text-destructive">{s.note[0].toUpperCase() + s.note.slice(1)}</span> : null}
            </span>
            {s.secs !== undefined ? (
              <span className="shrink-0 text-[13px] text-muted-foreground tabular-nums">{s.secs < 1 ? '< 1 s' : formatDuration(s.secs)}</span>
            ) : null}
          </li>
        ))}
      </ol>
    </Card>
  )
}

/** The log as text, for the clipboard and the download. */
const logText = (d: Detail) => d.events.map((e) => `${e.at} ${e.message}`).join('\n')

function DeployLog({ d }: { d: Detail }) {
  return (
    <Card aria-labelledby="dd-log" className="gap-0 overflow-hidden p-0">
      <div className="flex items-center gap-2.5 border-b border-divider py-1.5 pr-2 pl-4">
        <span
          aria-hidden="true"
          className={cn('size-2 rounded-full', running(d) ? 'animate-pulse bg-success motion-reduce:animate-none' : 'bg-faint')}
        />
        <h2 id="dd-log" className="m-0 text-[14px] font-medium text-heading">
          Deploy log
        </h2>
        <span className="flex-1 text-[13.5px] text-muted-foreground">{running(d) ? 'streaming' : whenIn(d.created_at)}</span>
        <CopyButton text={logText(d)} label="the log" />
      </div>
      <ScrollArea className="bg-background [&>[data-slot=scroll-area-viewport]]:max-h-[420px]">
        <ol className="m-0 list-none px-4 py-3 font-mono text-[12.5px] leading-[1.75]">
          {d.events.map((e, i) => (
            <li key={`${e.at}${i}`} className="@min-[600px]/pane:flex @min-[600px]/pane:gap-4">
              <time dateTime={e.at} className="mr-2 shrink-0 text-faint @min-[600px]/pane:mr-0">
                {formatClock(e.at).slice(-8)}
              </time>
              <span
                className={cn(
                  'min-w-0 [overflow-wrap:anywhere] whitespace-pre-wrap',
                  e.level === 'error'
                    ? 'text-destructive'
                    : e.level === 'warn'
                      ? 'text-warning'
                      : e.message === 'Ready'
                        ? 'text-success'
                        : 'text-foreground',
                )}
              >
                {e.message}
              </span>
            </li>
          ))}
          {d.events.length === 0 ? <li className="text-muted-foreground">Nothing written yet.</li> : null}
        </ol>
      </ScrollArea>
    </Card>
  )
}

export function DeploymentDetail() {
  const { project } = useScopedProject()
  const environment = project?.environment ?? 'production'
  const { slug = '', id = '' } = useParams()
  const detail = useDeployment(slug, id)
  const d = detail.data
  const name = d ? [d.target, shortSha(d.commit)].filter(Boolean).join(' · ') : undefined
  useDocumentTitle(name ?? 'Deploy')
  usePaneCrumb(name)
  const all = useTargetDeployments(d?.target, slug)
  const act = useDeployAction()
  const removePreviews = useRemovePreviews()
  const [confirm, setConfirm] = useState<{
    title: string
    text: string
    run: () => Promise<unknown>
    label: string
    destructive?: boolean
  } | null>(null)

  if (detail.error || !d) {
    return <DetailState error={detail.error} what="deploy" back={{ to: paths.deploys(slug), label: 'Back to deploys' }} />
  }

  const history = (all.data ?? [])
    .filter((x) => x.project === d.project && x.target === d.target && x.environment === 'production')
    .sort((a, b) => b.created_at.localeCompare(a.created_at))
  const live = history.find((x) => x.active)
  // What "Roll back" goes to: the last good one before what's live now.
  const before = live ? history.find((x) => x.status === 'ready' && !x.active && x.created_at < live.created_at) : undefined
  const env = envLabel(d, environment)
  const pr = prUrl(d)
  const sha = shortSha(d.commit)
  const byGithub = !!(d.repository || d.ci_url)
  // An old one can come back; the live one can give way to the one before it.
  const again = d.environment !== 'production' ? undefined : d.active ? before : d.status === 'ready' ? d : undefined

  const serveAgain = (x: Deployment) =>
    setConfirm({
      title: `Serve ${shortSha(x.commit) || 'this deploy'} again?`,
      text: `${x.target} in ${env.toLowerCase()} switches back to it straight away${x.kind === 'app' ? '; it starts first' : ''}.`,
      label: 'Serve again',
      destructive: false,
      run: () => act.mutateAsync({ slug: x.project, id: x.id, action: 'activate' }),
    })

  const download = () => {
    const url = URL.createObjectURL(new Blob([`${logText(d)}\n`], { type: 'text/plain' }))
    const a = document.createElement('a')
    a.href = url
    a.download = `${d.target}-${sha || d.id.slice(0, 8)}.log`
    a.click()
    URL.revokeObjectURL(url)
  }

  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <div className="flex flex-col gap-4 @min-[600px]/pane:flex-row @min-[600px]/pane:items-start @min-[600px]/pane:justify-between">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="m-0 font-mono text-[24px] font-semibold tracking-[-0.022em] text-heading">{d.target}</h1>
              <StatusBadge d={d} />
            </div>
            <div className="mt-1 text-muted-foreground">
              {env}
              {sha ? (
                <>
                  {' · '}
                  <span className="font-mono text-[13px]">{sha}</span>
                </>
              ) : null}
              {d.message ? `${sha ? ' ' : ' · '}${d.message}` : ''}
              {d.branch ? (
                <>
                  {' · '}
                  <span className="font-mono text-[13px]">{d.branch}</span>
                </>
              ) : null}
            </div>
          </div>
          <div className="flex shrink-0 flex-wrap gap-2">
            {d.environment === 'preview' && d.active ? (
              <Button
                variant="danger-outline"
                onClick={() =>
                  setConfirm({
                    title: `Remove the old previews of #${d.pr}?`,
                    text: 'Previews are gone; this clears one left from before. Its targets stop serving, and its files and containers go.',
                    label: 'Remove previews',
                    run: () => removePreviews.mutateAsync({ slug: d.project, pr: d.pr ?? 0 }),
                  })
                }
              >
                Remove previews
              </Button>
            ) : null}
            <Button variant="secondary" onClick={download} disabled={d.events.length === 0}>
              <DownloadIcon className="size-4" aria-hidden="true" />
              Download log
            </Button>
            {d.url && d.status === 'ready' && d.active ? (
              <Button asChild>
                <a href={d.url} target="_blank" rel="noreferrer" className="no-underline">
                  Open {d.kind === 'site' ? 'site' : d.target}
                  <ExternalLinkIcon className="size-3.5" aria-hidden="true" />
                </a>
              </Button>
            ) : null}
          </div>
        </div>

        {act.error ? <Alert tone="danger">{errorMessage(act.error)}</Alert> : null}

        {project ? <DeployRoles d={d} project={project} /> : null}
        <Steps d={d} live={live} />
        <DeployLog d={d} />
        {d.kind === 'app' && d.active && d.environment === 'production' ? <EnginePanel slug={d.project} /> : null}
      </div>

      <aside aria-label="About this deploy" className="rail">
        <RailSection title="This deploy">
          <dl className="m-0">
            <RailRow label="Target">
              <span className="font-mono text-[13px]">{d.target}</span> · {kindLabel[d.kind]}
            </RailRow>
            <RailRow label="Environment">
              {pr ? (
                <a href={pr} target="_blank" rel="noreferrer">
                  {env}
                </a>
              ) : (
                env
              )}
            </RailRow>
            {d.url ? (
              <RailRow label="Address">
                <a href={d.url} target="_blank" rel="noreferrer">
                  {hostOf(d.url)}
                </a>
              </RailRow>
            ) : null}
            {sha ? (
              <RailRow label="Commit">
                <span className="font-mono text-[13px]">{sha}</span>
                {d.branch ? (
                  <>
                    {' '}
                    on <span className="font-mono text-[13px]">{d.branch}</span>
                  </>
                ) : null}
              </RailRow>
            ) : null}
            <RailRow label="Started">
              {running(d) ? formatAgo(d.created_at) : formatWhen(d.created_at)}
              {d.author ? `, by ${d.author.split('@')[0]}` : ''}
            </RailRow>
            <RailRow label="From">{byGithub ? `A push to ${d.branch || 'GitHub'}` : 'The command line'}</RailRow>
            {artifactText(d) !== '—' ? (
              <RailRow label={d.kind === 'site' ? 'Files' : 'Release'} mono={d.kind !== 'site'}>
                {artifactText(d)}
              </RailRow>
            ) : null}
            {d.ci_url ? (
              <RailRow label="GitHub">
                <a href={d.ci_url} target="_blank" rel="noreferrer">
                  The CI run
                </a>
              </RailRow>
            ) : null}
          </dl>
        </RailSection>

        {history.length > 0 ? (
          <RailSection
            title={`${d.target} in ${env.toLowerCase()}`}
            link={history.length > 6 ? { to: paths.deploys(slug), label: 'All deploys' } : undefined}
          >
            <ul className="m-0 list-none p-0">
              {history.slice(0, 6).map((x) => (
                <li key={x.id} className="flex min-h-9 items-center gap-3">
                  <Link
                    to={paths.deploy(x.project, x.id)}
                    aria-current={x.id === d.id ? 'page' : undefined}
                    title={x.message}
                    className={cn(
                      'w-[104px] shrink-0 font-mono text-[13px] no-underline hover:text-ink',
                      x.id === d.id ? 'text-heading' : 'text-muted-foreground',
                    )}
                  >
                    {shortSha(x.commit) || x.id.slice(0, 8)}
                  </Link>
                  <StatusBadge d={x} />
                  <span className="text-[13px] text-muted-foreground">{formatAgo(x.ready_at ?? x.created_at, true)}</span>
                </li>
              ))}
            </ul>
          </RailSection>
        ) : null}

        {again ? (
          <RailSection title={d.active ? 'Roll back' : 'Bring it back'}>
            <p className="m-0 mb-3 text-muted-foreground">
              {d.active
                ? `If ${sha || 'this one'} goes wrong, serve ${shortSha(again.commit) || 'the one before'} again in one click.`
                : `It ran fine before it was replaced${live ? ` by ${shortSha(live.commit)}` : ''}, and can serve again as it was.`}
            </p>
            {d.active ? <RollBackRoles d={d} to={again} /> : null}
            <Button variant="secondary" size="sm" className="w-full" onClick={() => serveAgain(again)}>
              <Undo2Icon className="size-3.5" aria-hidden="true" />
              Serve {shortSha(again.commit) || 'the previous one'} again
            </Button>
          </RailSection>
        ) : null}
        {project ? <DeployRolesRail d={d} project={project} /> : null}
      </aside>

      <ConfirmDialog
        open={!!confirm}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={confirm?.title ?? ''}
        description={confirm?.text ?? ''}
        confirmLabel={confirm?.label ?? 'OK'}
        destructive={confirm?.destructive ?? true}
        onConfirm={() => confirm?.run() ?? Promise.resolve()}
      />
    </div>
  )
}
