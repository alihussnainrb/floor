import { ArrowRightIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { ClientsCard } from '@/components/identity/ClientsCard'
import { InviteDialog } from '@/components/identity/InviteDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjectRoles, useSuperAdmin, useTeam, useUsers } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { formatWhen, initials } from '@/lib/utils'
import { ProjectRoles } from '@/pages/identity/RolesTab'

/** The people who can open this project, with their role in it. */
function PeopleCard({ slug, onInvite }: { slug: string; onInvite: () => void }) {
  const users = useUsers()
  const mine = (users.data ?? []).filter((u) => u.roles.some((r) => r.project === slug))
  return (
    <Card aria-labelledby="pa-people">
      <CardHeader>
        <CardTitle id="pa-people">People{users.data ? ` · ${mine.length}` : ''}</CardTitle>
        <Button size="sm" onClick={onInvite}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Invite someone
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        {users.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : users.error ? (
          <p className="m-0 text-destructive" role="alert">
            {errorMessage(users.error)}
          </p>
        ) : mine.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">Nobody has a role here yet. Invite someone, and pick their role.</p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {mine.map((u) => (
              <li key={u.id} className="border-b border-divider last:border-b-0">
                <Link to={paths.person(u.id)} className="flex flex-wrap items-center gap-3 py-2.5 text-foreground no-underline hover:text-ink">
                  <span className="flex size-8 shrink-0 items-center justify-center rounded-full bg-divider text-[13px] font-medium text-foreground">
                    {initials(u.name)}
                  </span>
                  <span className="flex min-w-0 flex-[2_1_200px] flex-col">
                    <span className="font-medium text-ink">{u.name}</span>
                    <span className="truncate text-[14px] text-muted-foreground">
                      {u.email}
                      {u.org ? ` · ${u.org.name}` : ''}
                    </span>
                  </span>
                  <span className="flex flex-wrap gap-1.5">
                    {u.roles
                      .filter((r) => r.project === slug)
                      .map((r) => (
                        <Badge key={r.role} tone="brand" className="font-mono">
                          {r.role}
                        </Badge>
                      ))}
                  </span>
                  <span className="flex-[1_1_120px] text-right text-[14px] text-muted-foreground">
                    {u.status === 'disabled'
                      ? 'Turned off'
                      : u.last_sign_in_at
                        ? `Signed in ${formatWhen(u.last_sign_in_at)}`
                        : u.invite_expires_at
                          ? 'Invited'
                          : 'Never signed in'}
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        )}
        <p className="m-0 text-[14px] text-muted-foreground">
          Floor&apos;s operators can open every project. They&apos;re under{' '}
          <Link to={paths.people} className="font-medium no-underline">
            Admin › People
          </Link>
          .
        </p>
      </CardContent>
    </Card>
  )
}

/** A customer's team: everyone in it opens every one of its projects, this one too. */
function TeamCard() {
  const team = useTeam()
  const members = team.data?.members ?? []
  const owner = team.data?.role === 'owner'
  return (
    <Card aria-labelledby="pa-team">
      <CardHeader>
        <CardTitle id="pa-team">Your team{team.data ? ` · ${members.length}` : ''}</CardTitle>
        <Button asChild size="sm" variant={owner ? 'primary' : 'secondary'}>
          <Link to={paths.team} className="no-underline">
            {owner ? (
              <>
                <PlusIcon className="size-4" aria-hidden="true" />
                Invite someone
              </>
            ) : (
              <>
                Open Team
                <ArrowRightIcon className="size-4" aria-hidden="true" />
              </>
            )}
          </Link>
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        {team.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : team.error ? (
          <p className="m-0 text-destructive" role="alert">
            {errorMessage(team.error)}
          </p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {members.map((m) => (
              <li key={m.id} className="flex flex-wrap items-center gap-3 border-b border-divider py-2.5 last:border-b-0">
                <span className="flex size-8 shrink-0 items-center justify-center rounded-full bg-divider text-[13px] font-medium text-foreground">
                  {initials(m.name)}
                </span>
                <span className="flex min-w-0 flex-[2_1_200px] flex-col">
                  <span className="font-medium text-ink">
                    {m.name}
                    {m.id === team.data?.you ? <span className="font-normal text-muted-foreground"> (you)</span> : null}
                  </span>
                  <span className="truncate text-[14px] text-muted-foreground">{m.email}</span>
                </span>
                <Badge tone={m.role === 'owner' ? 'brand' : 'neutral'}>{m.role === 'owner' ? 'Owner' : 'Developer'}</Badge>
                <span className="flex-[1_1_120px] text-right text-[14px] text-muted-foreground">
                  {m.status === 'invited' ? 'Invited' : m.last_sign_in_at ? `Signed in ${formatWhen(m.last_sign_in_at)}` : 'Never signed in'}
                </span>
              </li>
            ))}
          </ul>
        )}
        <p className="m-0 text-[14px] text-muted-foreground">
          Everyone in your team can open all its projects. {owner ? 'Owners invite people and change roles' : 'An owner invites people'} on the{' '}
          <Link to={paths.team} className="font-medium no-underline">
            Team
          </Link>{' '}
          page.
        </p>
      </CardContent>
    </Card>
  )
}

/** Who can use a project, its roles, and the apps that sign people in to it. */
export function Access() {
  const { project, loading } = useScopedProject()
  const superAdmin = useSuperAdmin()
  const roles = useProjectRoles(project?.slug ?? '')
  const [inviting, setInviting] = useState(false)
  if (loading || !project || superAdmin === undefined) return <p className="text-muted-foreground">Loading…</p>

  const issuer = typeof window === 'undefined' ? '' : window.location.origin
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Sign-in and access"
        description={
          superAdmin
            ? `Who can use ${project.name}, and the apps that sign them in.`
            : `Who works on ${project.name}, the roles its own users hold, and the apps that sign them in.`
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {superAdmin ? <PeopleCard slug={project.slug} onInvite={() => setInviting(true)} /> : <TeamCard />}
          {roles.error ? (
            <p className="m-0 text-destructive">{errorMessage(roles.error)}</p>
          ) : roles.isPending ? (
            <p className="m-0 text-muted-foreground">Loading roles…</p>
          ) : (
            <ProjectRoles project={project} saved={roles.data} titled />
          )}
          <ClientsCard slug={project.slug} host={project.hostnames[0]} />
        </div>
        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Who can open it</h3>
            <span className="text-[13.5px] text-muted-foreground">
              {superAdmin
                ? 'People with a role here, and Floor’s operators, who can open every project.'
                : 'Everyone in your team opens every one of its projects. Owners can also delete a project and change billing.'}
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Your users&apos; roles</h3>
            <span className="text-[13.5px] text-muted-foreground">The roles and permissions inside your product&apos;s organizations live in Auth.</span>
            <Link to={paths.authRoles(project.slug)} className="flex items-center gap-1.5 text-[13.5px] text-ink no-underline hover:underline">
              Roles and permissions
              <ArrowRightIcon className="size-3.5" aria-hidden="true" />
            </Link>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Signing in with Floor</h3>
            <span className="text-[13.5px] text-muted-foreground">Sign-in clients use OpenID Connect. Discovery is at</span>
            <code className="font-mono text-[12.5px] break-all text-ink">{issuer}/.well-known/openid-configuration</code>
          </section>
        </aside>
      </div>
      {superAdmin ? <InviteDialog open={inviting} onOpenChange={setInviting} /> : null}
    </div>
  )
}
