import { ExternalLinkIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { useNavigate } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { AddressesCard } from '@/components/project/AddressesCard'
import { MapSettingsCard } from '@/components/project/MapSettingsCard'
import { ColorPicker } from '@/components/project/ColorPicker'
import { RepoCard } from '@/components/project/RepoCard'
import { TimeZoneInput } from '@/components/project/TimeZoneInput'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { PageSkeleton } from '@/components/ui/skeleton'
import { errorMessage, type Project } from '@/lib/api'
import { projectColor } from '@/lib/colors'
import { paths } from '@/lib/paths'
import { useDeleteProject, useProjectData, useProjectDomains, useUpdateProject } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { formatDate, timeIn } from '@/lib/utils'

function ErrorLine({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {errorMessage(error)}
    </p>
  )
}

/** Name and colour. The short name (slug) can't change: it's the prefix everywhere. */
function ProjectCard({ project }: { project: Project }) {
  const update = useUpdateProject(project.slug)
  const [name, setName] = useState(project.name)
  const color = projectColor(project.slug, project.color)
  const nameError = name.trim() ? null : 'Give the project a name.'
  const changed = name.trim() !== project.name

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (nameError || !changed) return
    await update.mutateAsync({ name: name.trim() }).catch(() => null)
  }

  return (
    <Card aria-labelledby="ps-project">
      <CardHeader>
        <CardTitle id="ps-project">Project</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {/* Both fields start at the top, whatever line sits under either; Save sits beside the
            name it saves. */}
        <form onSubmit={save} className="flex flex-wrap items-start gap-x-4 gap-y-3" noValidate>
          <div className="min-w-0 flex-[2_1_300px]">
            <Field label="Name" htmlFor="ps-name" error={nameError}>
              <div className="flex items-center gap-2">
                <Input id="ps-name" aria-label="Project name" className="min-w-0 flex-1" value={name} onChange={(e) => setName(e.target.value)} />
                <Button type="submit" variant="secondary" className="shrink-0" disabled={!changed || !!nameError || update.isPending}>
                  {update.isPending && changed ? 'Saving…' : 'Save'}
                </Button>
              </div>
            </Field>
          </div>
          <div className="min-w-0 flex-[1_1_160px]">
            <Field label="Short name" htmlFor="ps-slug" hint="Can't change">
              <Input id="ps-slug" value={project.slug} readOnly className="bg-background font-mono text-subtle" />
            </Field>
          </div>
        </form>
        <div className="flex flex-col gap-2">
          <span id="ps-color" className="text-[14px] font-medium text-heading">
            Colour
          </span>
          <ColorPicker labelId="ps-color" value={color} disabled={update.isPending} onChange={(c) => update.mutate({ color: c })} />
          <span className="text-[14px] text-muted-foreground">
            Its mark in the sidebar, the project switcher and All projects.
          </span>
        </div>
        <ErrorLine error={update.error} />
      </CardContent>
    </Card>
  )
}

/** Whose midnight and whose 02:00 the project goes by. */
function TimeZoneCard({ project }: { project: Project }) {
  const update = useUpdateProject(project.slug)
  const [zone, setZone] = useState(project.timezone)
  const now = timeIn(zone.trim())
  const changed = zone.trim() !== project.timezone

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!now || !changed) return
    await update.mutateAsync({ timezone: zone.trim() }).catch(() => null)
  }

  return (
    <Card aria-labelledby="ps-zone">
      <CardHeader>
        <CardTitle id="ps-zone">Time zone</CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        <form onSubmit={save} noValidate>
          <Field
            label="Schedules and daily counts use"
            htmlFor="ps-tz"
            error={now ? null : 'Pick one from the list, like Europe/Berlin.'}
            hint={now ? `It's ${now} there now.` : undefined}
          >
            <div className="flex items-center gap-2">
              <div className="min-w-0 max-w-[340px] flex-1">
                <TimeZoneInput id="ps-tz" value={zone} onChange={setZone} />
              </div>
              <Button type="submit" variant="secondary" className="shrink-0" disabled={!changed || !now || update.isPending}>
                {update.isPending ? 'Saving…' : 'Save'}
              </Button>
            </div>
          </Field>
        </form>
        <p className="m-0 text-[14px] text-muted-foreground">
          A schedule that names a time zone of its own keeps it. The others move with this one.
        </p>
        <ErrorLine error={update.error} />
      </CardContent>
    </Card>
  )
}

/** The names Floor set aside for the project: its short name is the prefix everywhere. */
function SetAside({ project: p }: { project: Project }) {
  const data = useProjectData(p.slug)
  const db = data.db.data
  const cache = data.cache.data
  const none = <span className="text-muted-foreground">None yet</span>
  return (
    <>
      <RailSection title="Set aside for it">
        <dl className="m-0">
          <RailRow label="Device topics" mono>
            {p.slug}/#
          </RailRow>
          <RailRow label="Camera paths" mono>
            {p.slug}/*
          </RailRow>
          <RailRow label="Files" mono>
            {p.slug}/
          </RailRow>
          <RailRow label="Key-value" mono>
            {p.slug}
          </RailRow>
        </dl>
      </RailSection>
      <RailSection title="Its data" link={{ to: paths.database(p.slug), label: 'Open' }}>
        <dl className="m-0">
          <RailRow label="Database" mono={!!db}>
            {data.db.isPending ? '…' : db ? db.name : data.db.isLoadingError ? '—' : none}
          </RailRow>
          {db ? (
            <RailRow label="Its role" mono>
              {db.role}
            </RailRow>
          ) : null}
          <RailRow label="Cache" mono={!!cache}>
            {data.cache.isPending ? '…' : cache ? `${cache.key_prefix}*` : data.cache.isLoadingError ? '—' : none}
          </RailRow>
        </dl>
      </RailSection>
      <RailSection title="The project">
        <dl className="m-0">
          <RailRow label="Made">{formatDate(p.created_at)}</RailRow>
          <RailRow label="Id" mono>
            {p.id}
          </RailRow>
        </dl>
      </RailSection>
    </>
  )
}

/** A project's settings: name and colour, addresses, repository, what Floor set aside, delete. */
export function Settings() {
  const { project, loading } = useScopedProject()
  const navigate = useNavigate()
  const remove = useDeleteProject()
  const domains = useProjectDomains(project?.slug ?? '')
  const [deleting, setDeleting] = useState(false)

  if (loading || !project) return <PageSkeleton />
  // One that answers, the team's own first.
  const live = domains.data?.domains.filter((d) => d.state === 'live') ?? []
  const primary = (live.find((d) => !d.from_floor) ?? live[0])?.hostname ?? project.hostnames[0]

  return (
    <>
      <PageHeader
        title="General"
        description="Its name, addresses, repository and map."
        actions={
          primary ? (
            <Button variant="secondary" asChild>
              <a href={`https://${primary}`} target="_blank" rel="noreferrer">
                Open {primary}
                <ExternalLinkIcon className="size-4" aria-hidden="true" />
              </a>
            </Button>
          ) : null
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {/* Remounted when the project changes, so its form starts from what's saved. */}
          <ProjectCard key={`${project.slug}:${project.name}`} project={project} />
          <TimeZoneCard key={`${project.slug}:${project.timezone}`} project={project} />
          <AddressesCard project={project} />
          <RepoCard slug={project.slug} />
          <MapSettingsCard slug={project.slug} />
          <Card className="flex-row flex-wrap items-center justify-between gap-4 px-4 py-4">
            <div className="flex-[1_1_300px]">
              <h2 className="m-0 text-[14px] font-medium text-heading">Delete this project</h2>
              <p className="m-0 mt-0.5 text-[14px] text-muted-foreground">
                Its apps and sites stop, its devices are signed out, and its files, releases and secrets are deleted. Delete its
                database and cache first. This can&apos;t be undone.
              </p>
            </div>
            <Button variant="danger-outline" onClick={() => setDeleting(true)}>
              Delete the project
            </Button>
          </Card>
        </div>
        <aside aria-label="About this project" className="rail">
          <SetAside project={project} />
        </aside>
      </div>
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${project.name}?`}
        description="Its apps stop, and its files, releases, devices, addresses and secrets are deleted for good."
        confirmLabel="Delete the project"
        typeToConfirm={project.slug}
        onConfirm={async () => {
          await remove.mutateAsync(project.slug)
          navigate(paths.home, { replace: true })
        }}
      />
    </>
  )
}
