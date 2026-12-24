import { ArrowRightIcon, CheckIcon, FileCodeIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { envLabel, shortSha } from '@/components/deploys/shared'
import { RailSection } from '@/components/layout/Rail'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import type { AuthRoleDiff, Deployment, DeploymentDetail, DeployPermissions, Project, UnknownRole } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAuthRoles, useAuthSettings, useProjectRoles } from '@/lib/queries'
import { plural } from '@/lib/utils'
import { listed, nounOf, sourceOf } from '@/pages/auth/orgs-words'
import { DiffList } from '@/pages/auth/role-parts'
import { Callout, CommitOnGithub, UnknownOrgRoles, UnknownRoleNote, UseCodeDialog } from '@/pages/auth/role-source'

/** A project's Auth, for the words a deploy's changes need. Whoever may see the deploy may not see it. */
function useAuthOf(slug: string) {
  const settings = useAuthSettings(slug).data
  const roles = useAuthRoles(slug).data
  const app = useProjectRoles(slug).data
  return {
    settings,
    roles,
    app,
    orgs: !!settings?.orgs.on,
    noun: nounOf(settings?.orgs),
    nameOf: (key: string) => roles?.roles.find((r) => r.key === key)?.name ?? key,
  }
}

/** What the deploy gave and took itself: nothing in organization roles while the console decides. */
const changed = (p: DeployPermissions) => ({ app: p.roles, org: p.console ? [] : p.org_roles })

function Changes({ p, auth }: { p: DeployPermissions; auth: ReturnType<typeof useAuthOf> }) {
  const { app, org } = changed(p)
  const { noun } = auth
  const inOrgs = (d: AuthRoleDiff) => (d.orgs ? `in ${plural(d.orgs, noun.one, noun.many)}` : '')
  const rest = (n: number | undefined, done: number, one: string) =>
    done === 0 ? `${one}s` : n && n > done ? (n - done === 1 ? `the other ${one}` : `the other ${plural(n - done, one)}`) : ''
  const same = auth.orgs
    ? [rest(auth.app?.length, app.length, 'app-wide role'), rest(auth.roles?.roles.length, org.length, `${noun.one} role`)]
    : [rest(auth.app?.length, app.length, 'role')]
  const words = listed(same.filter(Boolean))
  if (app.length + org.length === 0) return <Same>No role gets or loses anything</Same>
  return (
    <>
      {org.length > 0 ? (
        <DiffList className="gap-3" diffs={org} nameOf={auth.nameOf} permissions={auth.roles?.permissions ?? []} where={inOrgs} />
      ) : null}
      {app.length > 0 ? (
        <DiffList
          className="gap-3"
          diffs={app}
          nameOf={(k) => k}
          permissions={auth.roles?.permissions ?? []}
          where={auth.orgs ? () => '· app-wide role' : undefined}
        />
      ) : null}
      {words ? <Same>{words[0].toUpperCase() + words.slice(1)}: no change</Same> : null}
    </>
  )
}

function Same({ children }: { children: React.ReactNode }) {
  return (
    <p className="m-0 flex items-start gap-2 text-[14px] text-muted-foreground">
      <CheckIcon className="mt-[3px] size-4 shrink-0 text-success" aria-hidden="true" />
      <span>{children}</span>
    </p>
  )
}

/** On a deploy's page: what its code changed in who may do what, and in production when it's an environment's. */
export function DeployRoles({ d, project }: { d: DeploymentDetail; project: Project }) {
  const p = d.permissions
  const slug = project.slug
  const auth = useAuthOf(slug)
  const [using, setUsing] = useState(false)
  if (!p) return null
  const source = sourceOf(auth.roles)
  const { app, org } = changed(p)
  const commit = <CommitOnGithub repository={d.repository} commit={d.commit} />
  // Only the live one's names are worth adding: an older deploy's may be right by now.
  const stillUnknown = (list: UnknownRole[], has?: string[]) => (has ? list.filter((u) => !has.includes(u.role)) : list)
  const orgUnknown = stillUnknown(
    p.unknown_org_roles,
    auth.roles?.roles.map((r) => r.key),
  )
  const appUnknown = stillUnknown(
    p.unknown_roles,
    auth.app?.map((r) => r.role),
  )
  return (
    <>
      {p.production && project.parent ? <InProduction p={p.production} parent={project.parent} /> : null}
      <Card aria-labelledby="dd-roles" className="gap-0 p-0">
        <div className="flex items-start justify-between gap-3 border-b border-divider px-4 py-3">
          <div className="min-w-0">
            <h2 id="dd-roles" className="m-0 text-[14px] font-medium text-heading">
              Roles and permissions
            </h2>
            <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">
              {app.length + org.length > 0 ? 'What this deploy changed, from its permissions file.' : 'Compared with the deploy it replaced.'}
            </p>
          </div>
          {org.length > 0 && auth.orgs ? (
            <Link to={paths.authRoleChanges(slug)} className="shrink-0 text-[13px] text-muted-foreground no-underline hover:text-ink">
              In Changes
            </Link>
          ) : null}
        </div>
        <div className="flex flex-col gap-3 p-4">
          <Changes p={p} auth={auth} />
          {p.console ? (
            <Callout
              icon={<FileCodeIcon />}
              title="Roles left as they are"
              actions={
                <>
                  {d.active && source.code && !source.decides ? (
                    <Button variant="secondary" size="sm" onClick={() => setUsing(true)}>
                      Set them from code
                    </Button>
                  ) : null}
                  <Button variant="ghost" size="sm" asChild>
                    <Link to={paths.authRoles(slug)} className="no-underline">
                      Open Roles
                    </Link>
                  </Button>
                </>
              }
            >
              The code names {auth.noun.one} roles, but {project.name} sets them in the console. This deploy didn’t change them.
            </Callout>
          ) : null}
          {auth.settings && auth.roles && d.active ? (
            <UnknownOrgRoles slug={slug} settings={auth.settings} roles={auth.roles} unknown={orgUnknown} commit={commit} />
          ) : (
            orgUnknown.map((u) => <UnknownRoleNote key={u.role} role={u} org actions={d.repository ? commit : undefined} />)
          )}
          {appUnknown.map((u) => (
            <UnknownRoleNote
              key={u.role}
              role={u}
              org={false}
              actions={
                <>
                  <Button variant="secondary" size="sm" asChild>
                    <Link to={auth.orgs ? paths.authAppRoles(slug) : paths.authRoles(slug)} className="no-underline">
                      Open Roles
                    </Link>
                  </Button>
                  {commit}
                </>
              }
            />
          ))}
        </div>
      </Card>
      {using && auth.settings && auth.roles ? (
        <UseCodeDialog slug={slug} settings={auth.settings} roles={auth.roles} onClose={() => setUsing(false)} />
      ) : null}
    </>
  )
}

/** On an environment's deploy: what production would get and lose from the same code. */
function InProduction({ p, parent }: { p: DeployPermissions; parent: string }) {
  const auth = useAuthOf(parent)
  return (
    <Card aria-labelledby="dd-prod" className="gap-0 p-0">
      <div className="border-b border-divider px-4 py-3">
        <h2 id="dd-prod" className="m-0 text-[14px] font-medium text-heading">
          If this goes to production
        </h2>
        <p className="m-0 mt-0.5 text-[13.5px] text-muted-foreground">
          Compared with production as it was at this deploy. Production hasn’t changed.
        </p>
      </div>
      <div className="flex flex-col gap-3 p-4">
        <Changes p={p} auth={auth} />
        {p.console ? (
          <Callout icon={<FileCodeIcon />} title="Roles would stay as they are">
            Production sets {auth.noun.one} roles in the console, so this code wouldn’t change them.
          </Callout>
        ) : null}
        {p.unknown_org_roles.map((u) => (
          <UnknownRoleNote key={u.role} role={u} org where="in production" />
        ))}
        {p.unknown_roles.map((u) => (
          <UnknownRoleNote key={u.role} role={u} org={false} where="in production" />
        ))}
      </div>
    </Card>
  )
}

/** What going back to the deploy before gives and takes, in the rail's Roll back; nothing when no role changed. */
export function RollBackRoles({ d, to }: { d: DeploymentDetail; to: Deployment }) {
  const auth = useAuthOf(d.permissions ? d.project : '')
  if (!d.permissions) return null
  const { app, org } = changed(d.permissions)
  const names = [...org.map((r) => auth.nameOf(r.role)), ...app.map((r) => r.role)]
  if (names.length === 0) return null
  return (
    <p className="m-0 mb-3 text-muted-foreground">
      Serving {shortSha(to.commit) || 'it'} again also gives {names.length > 4 ? `${names.length} roles` : listed(names)} back what{' '}
      {names.length === 1 ? 'it' : 'they'} had before this deploy.
    </p>
  )
}

export function DeployRolesRail({ d, project }: { d: DeploymentDetail; project: Project }) {
  const auth = useAuthOf(d.permissions ? project.slug : '')
  if (!d.permissions) return null
  return (
    <>
      {project.parent ? (
        <RailSection title="When roles change">
          <p className="m-0 text-muted-foreground">
            {envLabel(d, project.environment)} has its own users and roles, and its deploys change only those. Production changes when this code
            deploys there, and that deploy’s page shows it.
          </p>
        </RailSection>
      ) : null}
      <RailSection title="Roles and permissions">
        <p className="m-0 mb-2 text-muted-foreground">
          {!auth.orgs
            ? 'Your code says what each role may do.'
            : sourceOf(auth.roles).decides
              ? 'Set in code. Floor permissions are still set in the console.'
              : `Your code says what app-wide roles may do. ${auth.noun.One} roles are set in the console.`}
        </p>
        <Link to={paths.authRoles(project.slug)} className="inline-flex items-center gap-1.5 text-muted-foreground no-underline hover:text-ink">
          Open Roles and permissions
          <ArrowRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      </RailSection>
    </>
  )
}
