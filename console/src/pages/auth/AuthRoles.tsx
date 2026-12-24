import { BookOpenIcon, ChevronRightIcon, EllipsisIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link, Navigate } from 'react-router'

import { LoadErrorPage } from '@/components/layout/LoadError'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { SearchInput } from '@/components/ui/search-input'
import { PageSkeleton } from '@/components/ui/skeleton'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { AuthRole, AuthRoles as Roles, AuthSettings, Project } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAuthRoleChanges } from '@/lib/queries'

import { ProjectRolesCard, RoleCodeSection, SignupRoleSection, SingleOrgRoles } from './ProjectRoles'
import { actorOf, changedAt, changeTitle, nounOf, people, reached, sourceOf } from './orgs-words'
import { EditRoleDialog, MAX_ROLES, RailCode, RemoveRoleDialog, RoleMenu, RolesHeader, Steps, useRolesPage } from './role-parts'
import { CodeSays, Facts, FromCodeTag, SourceSection, UnknownInCode } from './role-source'

/**
 * One of the Roles and permissions pages, once its project, settings and roles are here. Without
 * organizations there's only the first, with the project's own roles.
 */
export function WithRoles({ children }: { children: (p: { project: Project; settings: AuthSettings; roles: Roles }) => React.ReactNode }) {
  const { project, loading, settings, roles } = useRolesPage()
  if (loading || !project) return <PageSkeleton />
  if (settings.isLoadingError) return <LoadErrorPage title="Roles and permissions" error={settings.error} what="the settings" />
  if (settings.data && !settings.data.orgs.on) return <Navigate to={paths.authRoles(project.slug)} replace />
  if (roles.isLoadingError) return <LoadErrorPage title="Roles and permissions" error={roles.error} what="the roles" />
  if (!roles.data || !settings.data) return <PageSkeleton />
  return children({ project, settings: settings.data, roles: roles.data })
}

/** Auth › Roles and permissions: the roles first. With organizations off, the project's own. */
export function AuthRoles() {
  const { project, settings } = useRolesPage()
  if (project && settings.data && !settings.data.orgs.on) return <SingleOrgRoles project={project} settings={settings.data} />
  return <WithRoles>{(p) => <OrgRoles {...p} />}</WithRoles>
}

function OrgRoles({ project, settings, roles }: { project: Project; settings: AuthSettings; roles: Roles }) {
  const slug = project.slug
  const noun = nounOf(settings.orgs)
  const [q, setQ] = useState('')
  const [editing, setEditing] = useState<AuthRole | null>(null)
  const [removing, setRemoving] = useState<AuthRole | null>(null)
  const w = q.trim().toLowerCase()
  const shown = roles.roles.filter((r) => !w || [r.name, r.key, r.description].some((t) => t.toLowerCase().includes(w)))
  const all = roles.permissions.length
  return (
    <div className="flex flex-col gap-6">
      <RolesHeader project={project} settings={settings} roles={roles} primary />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <UnknownInCode slug={slug} settings={settings} roles={roles} />
          <Card className="gap-0 overflow-hidden p-0">
            <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-3">
              <SearchInput aria-label="Search roles" placeholder="Search roles" value={q} onChange={(e) => setQ(e.target.value)} />
              <span className="ml-auto flex items-center gap-3 text-[13.5px] text-muted-foreground tabular-nums">
                {sourceOf(roles).decides ? <FromCodeTag /> : null}
                {roles.roles.length} of {MAX_ROLES} roles
              </span>
            </div>
            {shown.length === 0 ? (
              <p className="m-0 px-4 py-4 text-[14px] text-subtle">No role matches.</p>
            ) : (
              <Table stack="lines" stackBelow={620} className="text-[14px]">
                <TableHeader>
                  <TableRow>
                    <TableHead>Role</TableHead>
                    <TableHead>What it&apos;s for</TableHead>
                    <TableHead>Permissions</TableHead>
                    <TableHead className="text-right">People</TableHead>
                    <TableHead>
                      <span className="sr-only">Who gets it</span>
                    </TableHead>
                    <TableHead>
                      <span className="sr-only">Actions</span>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {shown.map((r) => {
                    const n = r.permissions.length
                    return (
                      <TableRow key={r.key}>
                        <TableCell>
                          <Link to={paths.authRole(slug, r.key)} className="flex min-w-0 flex-col text-foreground no-underline">
                            <span className="font-medium text-heading">{r.name}</span>
                            <span className="font-mono text-[12.5px] text-faint stacked:hidden">{r.key}</span>
                          </Link>
                        </TableCell>
                        <TableCell data-line className="text-muted-foreground">
                          {r.description}
                        </TableCell>
                        <TableCell data-suffix="permissions">
                          <span className="tabular-nums">
                            {n} <span className="text-faint">of {all}</span>
                          </span>
                          <span aria-hidden="true" className="mt-1.5 block h-1 w-[108px] overflow-hidden rounded-full bg-active stacked:hidden">
                            <span className="block h-full rounded-full bg-success" style={{ width: `${all ? (100 * n) / all : 0}%` }} />
                          </span>
                        </TableCell>
                        <TableCell data-suffix={r.members === 1 ? 'person' : 'people'} className="text-right tabular-nums">
                          {r.members.toLocaleString('en-GB')}
                        </TableCell>
                        <TableCell>
                          <span className="flex flex-wrap gap-1.5">
                            {r.key === roles.creator_role ? <Badge>New {noun.many}</Badge> : null}
                            {r.key === roles.default_role ? <Badge>People who join</Badge> : null}
                          </span>
                        </TableCell>
                        <TableCell data-actions className="w-20 py-1.5 text-right whitespace-nowrap">
                          <RoleMenu
                            role={r}
                            roles={roles}
                            settings={settings}
                            slug={slug}
                            onEdit={() => setEditing(r)}
                            onRemove={() => setRemoving(r)}
                            trigger={
                              <Button variant="ghost" size="icon" aria-label={`Actions for ${r.name}`}>
                                <EllipsisIcon aria-hidden="true" />
                              </Button>
                            }
                          />
                          <Link
                            to={paths.authRole(slug, r.key)}
                            aria-label={`Open ${r.name}`}
                            className="inline-grid size-8 place-items-center rounded-full align-middle text-faint hover:bg-active hover:text-ink"
                          >
                            <ChevronRightIcon className="size-4" aria-hidden="true" />
                          </Link>
                        </TableCell>
                      </TableRow>
                    )
                  })}
                </TableBody>
              </Table>
            )}
          </Card>
        </div>
        <RolesRail project={project} settings={settings} roles={roles} />
      </div>
      {editing ? <EditRoleDialog slug={slug} role={editing} onClose={() => setEditing(null)} /> : null}
      {removing ? <RemoveRoleDialog slug={slug} role={removing} roles={roles.roles} onClose={() => setRemoving(null)} /> : null}
    </div>
  )
}

function RolesRail({ project, settings, roles }: { project: Project; settings: AuthSettings; roles: Roles }) {
  const slug = project.slug
  const noun = nounOf(settings.orgs)
  const { decides } = sourceOf(roles)
  const last = useAuthRoleChanges(slug).data?.[0]
  const nameOf = (key: string) => roles.roles.find((r) => r.key === key)?.name ?? key
  // Shortest first: the samples fit beside the page.
  const keys = roles.permissions.flatMap((p) => (p.system ? [] : p.key)).sort((a, b) => a.length - b.length)
  const [one = 'devices:command', two = one] = keys
  return (
    <aside aria-label="How roles are used" className="rail">
      {decides ? (
        <>
          <SourceSection project={project} settings={settings} roles={roles} />
          <CodeSays roles={roles} noun={noun} />
        </>
      ) : null}
      <RailSection title="Who gets which role">
        <Facts
          items={[
            { label: `New ${noun.many} get`, value: nameOf(roles.creator_role) },
            { label: 'People who join get', value: nameOf(roles.default_role) },
            { label: 'In tokens as', value: <code className="font-mono text-[13px]">org_role</code> },
          ]}
        />
        <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">
          {decides ? 'Set here from a role’s menu, not in code. So are adding, renaming and removing roles.' : 'Change either from a role’s menu.'}
        </p>
      </RailSection>
      {decides ? null : <SourceSection project={project} settings={settings} roles={roles} />}
      {last && !decides ? (
        <RailSection title="Last change" link={{ to: paths.authRoleChanges(slug), label: 'All changes' }}>
          <div className="flex gap-3">
            <span aria-hidden="true" className="mt-[7px] size-2 shrink-0 rounded-full bg-success" />
            <div className="min-w-0">
              <div className="[overflow-wrap:anywhere] text-heading">{changeTitle(last, nameOf)}</div>
              <div className="text-[13px] [overflow-wrap:anywhere] text-muted-foreground">
                {actorOf(last.actor).name} · {changedAt(last.at)} · {people(reached(last.roles))}
              </div>
            </div>
          </div>
        </RailSection>
      ) : null}
      {decides ? null : (
        <RailSection title="Check it in your backend">
          <RailCode>{`// 403 unless their role may
cx.require("${one}")?;

if cx.can("${two}") {
    // show the button
}`}</RailCode>
          <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">
            {decides
              ? 'What a deploy changes reaches running apps within about a minute.'
              : 'A saved change reaches running apps within about a minute, with no deploy.'}
          </p>
        </RailSection>
      )}
      <RailSection title="Read more">
        <a
          className="flex items-center gap-2 text-muted-foreground no-underline hover:text-ink"
          href="https://github.com/alihussnainrb/floor/blob/main/docs/auth.md#organizations"
          target="_blank"
          rel="noreferrer"
        >
          <BookOpenIcon className="size-4" aria-hidden="true" />
          Roles in the auth docs
        </a>
      </RailSection>
    </aside>
  )
}

/** Roles and permissions › App-wide roles: for people who aren't tied to one organization. */
export function AuthAppRoles() {
  usePaneCrumb('App-wide roles')
  return (
    <WithRoles>
      {({ project, settings, roles }) => {
        const noun = nounOf(settings.orgs)
        return (
          <div className="flex flex-col gap-6">
            <RolesHeader project={project} settings={settings} roles={roles} />
            <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
              <div className="min-w-0 flex-[999_1_560px]">
                <ProjectRolesCard
                  project={project}
                  settings={settings}
                  about={`For people not tied to one ${noun.one}, like your own support staff.`}
                />
              </div>
              <aside aria-label="About app-wide roles" className="rail">
                <RailSection title="Two kinds of role">
                  <Steps
                    items={[
                      <>
                        <b className="font-medium text-heading">{noun.One} roles</b> say what someone may do inside one {noun.one}.{' '}
                        {sourceOf(roles).decides ? 'Your code sets them too, marked org:.' : 'You set them here.'}
                      </>,
                      <>
                        <b className="font-medium text-heading">App-wide roles</b> stay the same in every {noun.one}. Your code says what they may do.
                      </>,
                    ]}
                  />
                </RailSection>
                <RoleCodeSection slug={project.slug} />
                <SignupRoleSection slug={project.slug} settings={settings} />
              </aside>
            </div>
          </div>
        )
      }}
    </WithRoles>
  )
}
