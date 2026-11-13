import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { CreateProjectDialog } from '@/components/CreateProjectDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage, type Health } from '@/lib/api'
import {
  useDevices,
  useMediaOverview,
  useMessageStats,
  useProjects,
  useReady,
  useSettings,
} from '@/lib/queries'
import { formatNowPkt } from '@/lib/utils'

function StatCard({
  label,
  value,
  note,
  pending,
}: {
  label: string
  value: React.ReactNode
  note: React.ReactNode
  pending?: boolean
}) {
  return (
    <div className="rounded-xl border border-border bg-card p-5">
      <div className="text-subtle">{label}</div>
      <div
        className={
          pending
            ? 'mt-1.5 text-[32px] font-extrabold tracking-[-0.02em] text-muted-foreground/60'
            : 'mt-1.5 text-[32px] font-extrabold tracking-[-0.02em] text-heading'
        }
      >
        {value}
      </div>
      <div className="mt-1.5 text-[13px] text-subtle">{note}</div>
    </div>
  )
}

function summary(health: Health | undefined, error: unknown) {
  if (error) return `floord can't be reached: ${errorMessage(error)}`
  if (!health) return 'Checking platform health…'
  return health.status === 'ok'
    ? 'Everything floord manages is running.'
    : 'Something floord depends on is down.'
}

const SERVICE_TONE = { ok: 'success', degraded: 'warning', down: 'danger', off: 'neutral' } as const
const SERVICE_LABEL = { ok: 'Operational', degraded: 'Degraded', down: 'Down', off: 'Off' } as const

export function Overview() {
  const ready = useReady()
  const projects = useProjects()
  const devices = useDevices()
  const messages = useMessageStats()
  const media = useMediaOverview()
  const settings = useSettings()
  const active = (devices.data ?? []).filter((d) => d.status === 'active')
  const online = active.filter((d) => d.online).length
  const waiting = (devices.data ?? []).filter((d) => d.status === 'pending').length
  const [creating, setCreating] = useState(false)

  const failing = ready.data?.checks?.filter((c) => !c.ok) ?? []
  const list = projects.data ?? []
  const hostnameCount = list.reduce((n, p) => n + p.hostnames.length, 0)

  return (
    <>
      <PageHeader
        title="Overview"
        description={`${formatNowPkt()}. ${summary(ready.data, ready.error)}`}
        actions={<Button onClick={() => setCreating(true)}>New project</Button>}
      />

      {failing.length > 0 ? (
        <Alert tone="danger">
          <p className="m-0">
            <strong className="font-bold">{failing.map((c) => c.name).join(', ')} unavailable.</strong>{' '}
            {failing[0].detail ?? 'floord reports this dependency as down.'} Projects and secrets
            can't be changed until it's back.
          </p>
        </Alert>
      ) : null}

      <section
        aria-label="Key numbers"
        className="grid grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-4"
      >
        <StatCard
          label="Projects"
          value={projects.isPending ? '…' : projects.error ? '—' : list.length}
          note={
            projects.isPending
              ? 'Loading…'
              : projects.error
                ? `Couldn't load: ${errorMessage(projects.error)}`
              : list.length === 0
                ? 'None yet. Create one per product.'
              : `${hostnameCount} hostname${hostnameCount === 1 ? '' : 's'} routed`
          }
        />
        <StatCard
          label="Devices online"
          value={devices.isPending ? '…' : online}
          pending={devices.isPending}
          note={
            devices.isPending ? (
              'Loading…'
            ) : devices.error ? (
              errorMessage(devices.error)
            ) : (
              <>
                of {active.length} active
                {waiting ? (
                  <>
                    {' · '}
                    <Link to="/devices">{waiting} waiting for approval</Link>
                  </>
                ) : null}
              </>
            )
          }
        />
        <StatCard
          label="Messages, 30 days"
          value={messages.isPending ? '…' : (messages.data?.total ?? 0).toLocaleString()}
          pending={messages.isPending}
          note={
            messages.isPending
              ? 'Loading…'
              : messages.error
                ? errorMessage(messages.error)
                : `${messages.data.failed} failed · ${messages.data.queued} queued · ${messages.data.received} received`
          }
        />
        <StatCard
          label="Live cameras"
          value={media.isPending ? '…' : (media.data?.live ?? 0)}
          pending={media.isPending}
          note={
            media.isPending
              ? 'Loading…'
              : media.error
                ? errorMessage(media.error)
                : `of ${media.data.cameras} · ${media.data.readers} watching · ${media.data.recording} recording`
          }
        />
      </section>

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(440px,100%),1fr))] gap-4">
        <Card aria-labelledby="ov-projects">
          <CardHeader>
            <CardTitle id="ov-projects">Projects</CardTitle>
            <Link to="/projects" className="font-semibold text-primary hover:text-primary-hover">
              View all
            </Link>
          </CardHeader>
          {projects.error ? (
            <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(projects.error)}</p>
          ) : projects.isPending ? (
            <p className="m-0 px-5 pb-5 text-muted-foreground">Loading projects…</p>
          ) : list.length === 0 ? (
            <div className="flex flex-col items-start gap-3 px-5 pb-5">
              <p className="m-0 text-subtle">
                No projects yet. Each InLights product (sac, stc, sl, …) gets one.
              </p>
              <Button variant="secondary" size="sm" onClick={() => setCreating(true)}>
                Create the first project
              </Button>
            </div>
          ) : (
            <ul className="m-0 list-none px-2 pb-2">
              {list.slice(0, 5).map((p) => (
                <li key={p.id}>
                  <Link
                    to={`/projects/${p.slug}`}
                    className="flex flex-wrap items-center gap-3.5 rounded-lg p-3 no-underline hover:bg-background"
                  >
                    <ProjectAvatar slug={p.slug} />
                    <div className="min-w-0 flex-[1_1_180px]">
                      <div className="font-bold text-heading">{p.name}</div>
                      <div className="truncate text-[13px] text-muted-foreground">
                        {p.hostnames[0] ?? 'No hostname yet'}
                        {p.hostnames.length > 1 ? ` · +${p.hostnames.length - 1} more` : ''}
                      </div>
                    </div>
                    {p.hostnames.length === 0 ? <Badge tone="neutral">Setting up</Badge> : null}
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card aria-labelledby="ov-health">
          <CardHeader>
            <CardTitle id="ov-health">Platform health</CardTitle>
            <span className="text-[13px] text-muted-foreground">Refreshes every 15 s</span>
          </CardHeader>
          <dl className="m-0 grid grid-cols-[1fr_auto] items-center gap-x-4 px-5 pb-3.5">
            <dt className="border-b border-divider py-2.5">
              <span className="font-bold text-heading">floord</span>{' '}
              <span className="text-[13px] text-muted-foreground">
                {ready.data ? `v${ready.data.version}` : ''}
              </span>
            </dt>
            <dd className="m-0 border-b border-divider py-2.5">
              {ready.error ? (
                <Badge tone="danger">Unreachable</Badge>
              ) : !ready.data ? (
                <Badge tone="neutral">Checking…</Badge>
              ) : ready.data.status === 'degraded' ? (
                <Badge tone="warning">Degraded</Badge>
              ) : (
                <Badge tone="success" className="border-transparent">
                  Operational
                </Badge>
              )}
            </dd>
            {(ready.data?.checks ?? []).map((check) => (
              <div key={check.name} className="contents">
                <dt className="border-b border-divider py-2.5">
                  <span className="font-bold text-heading capitalize">{check.name}</span>
                  {check.detail ? (
                    <div className="text-[13px] text-muted-foreground">{check.detail}</div>
                  ) : null}
                </dt>
                <dd className="m-0 border-b border-divider py-2.5">
                  {check.ok ? (
                    <Badge tone="success" className="border-transparent">
                      Operational
                    </Badge>
                  ) : (
                    <Badge tone="danger" className="border-transparent">
                      Down
                    </Badge>
                  )}
                </dd>
              </div>
            ))}
            {(settings.data?.services ?? []).map((svc) => (
              <div key={svc.name} className="contents">
                <dt className="border-b border-divider py-2.5">
                  <span className="font-bold text-heading">{svc.name}</span>
                  {svc.detail ? (
                    <div className="text-[13px] text-muted-foreground">{svc.detail}</div>
                  ) : null}
                </dt>
                <dd className="m-0 border-b border-divider py-2.5">
                  <Badge tone={SERVICE_TONE[svc.status]} className="border-transparent">
                    {SERVICE_LABEL[svc.status]}
                  </Badge>
                </dd>
              </div>
            ))}
          </dl>
          <div className="pb-2" />
        </Card>
      </div>

      <CreateProjectDialog open={creating} onOpenChange={setCreating} />
    </>
  )
}
