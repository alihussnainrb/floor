import { PlusIcon } from 'lucide-react'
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
import { useAllRoleDefs, useUsers } from '@/lib/queries'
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
                <Link
                  to={paths.person(u.id)}
                  className="flex flex-wrap items-center gap-3 py-2.5 text-foreground no-underline hover:text-ink"
                >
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
            Floor itself › People
          </Link>
          .
        </p>
      </CardContent>
    </Card>
  )
}

/** Who can use a project, its roles, and the apps that sign people in to it. */
export function Access() {
  const { project, loading } = useScopedProject()
  const { roleDefs, isPending: rolesPending, error: rolesError } = useAllRoleDefs()
  const [inviting, setInviting] = useState(false)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>

  return (
    <>
      <PageHeader title="Sign-in and access" description={`Who can use ${project.name}, and the apps that sign them in.`} />
      <PeopleCard slug={project.slug} onInvite={() => setInviting(true)} />
      {rolesError ? (
        <p className="m-0 text-destructive">{errorMessage(rolesError)}</p>
      ) : rolesPending ? (
        <p className="m-0 text-muted-foreground">Loading roles…</p>
      ) : (
        <ProjectRoles project={project} saved={roleDefs[project.slug] ?? []} titled />
      )}
      <ClientsCard slug={project.slug} host={project.hostnames[0]} />
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}
