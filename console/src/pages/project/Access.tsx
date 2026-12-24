import { ArrowRightIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link } from 'react-router'

import { CopyBlock } from '@/components/CopyBlock'
import { AiToolsOnDevices } from '@/components/identity/AiToolsOnDevices'
import { ClientsCard } from '@/components/identity/ClientsCard'
import { InviteDialog } from '@/components/identity/InviteDialog'
import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { PageSkeleton, SkeletonRows } from '@/components/ui/skeleton'
import { paths } from '@/lib/paths'
import { useSuperAdmin, useTeam, useUsers } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn, initials, whenIn } from '@/lib/utils'

/** One person's row: who they are, what they are here, and when they last signed in. */
function Person({ name, you, sub, badges, seen, to }: { name: string; you?: boolean; sub: string; badges: React.ReactNode; seen: string; to?: string }) {
  const row = 'flex items-center gap-3 px-4 py-2.5'
  const inside = (
    <>
      <span aria-hidden="true" className="flex size-8 shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-foreground">
        {initials(name)}
      </span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate text-[14px] font-medium text-ink">
          {name}
          {you ? <span className="font-normal text-muted-foreground"> (you)</span> : null}
        </span>
        <span className="truncate text-[13px] text-muted-foreground">
          {sub}
          <span className="@min-[600px]/pane:hidden"> · {seen}</span>
        </span>
      </span>
      <span className="flex shrink-0 flex-wrap justify-end gap-1.5">{badges}</span>
      <span className="w-[176px] shrink-0 text-right text-[13px] whitespace-nowrap text-muted-foreground @max-[600px]/pane:hidden">{seen}</span>
    </>
  )
  return (
    <li className="border-b border-divider last:border-b-0">
      {to ? (
        <Link to={to} className={cn(row, 'text-foreground no-underline hover:bg-active')}>
          {inside}
        </Link>
      ) : (
        <div className={row}>{inside}</div>
      )}
    </li>
  )
}

/** The people who can open this project, with their role in it. */
function PeopleCard({ slug, onInvite }: { slug: string; onInvite: () => void }) {
  const users = useUsers()
  const mine = (users.data ?? []).filter((u) => u.roles.some((r) => r.project === slug))
  return (
    <Card aria-labelledby="pa-people">
      <CardHeader>
        <CardTitle id="pa-people">People</CardTitle>
        <Button size="sm" onClick={onInvite}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Invite someone
        </Button>
      </CardHeader>
      {users.isPending ? (
        <SkeletonRows rows={3} />
      ) : users.isLoadingError ? (
        <LoadError error={users.error} what="the people" />
      ) : mine.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">Nobody has a role here yet. Invite someone, and pick their role.</p>
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {mine.map((u) => (
            <Person
              key={u.id}
              to={paths.person(u.id)}
              name={u.name}
              sub={u.org ? `${u.email} · ${u.org.name}` : u.email}
              badges={u.roles
                .filter((r) => r.project === slug)
                .map((r) => (
                  <Badge key={r.role} tone="brand" className="font-mono">
                    {r.role}
                  </Badge>
                ))}
              seen={
                u.status === 'disabled' ? 'Turned off' : u.last_sign_in_at ? `Signed in ${whenIn(u.last_sign_in_at)}` : u.invite_expires_at ? 'Invited' : 'Never signed in'
              }
            />
          ))}
        </ul>
      )}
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
        <CardTitle id="pa-team">Your team</CardTitle>
        <Button asChild size="sm" variant="secondary">
          <Link to={paths.team} className="no-underline">
            {owner ? 'Invite someone' : 'Open Team'}
            <ArrowRightIcon className="size-4" aria-hidden="true" />
          </Link>
        </Button>
      </CardHeader>
      {team.isPending ? (
        <SkeletonRows rows={3} />
      ) : team.isLoadingError ? (
        <LoadError error={team.error} what="your team" />
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {members.map((m) => (
            <Person
              key={m.id}
              name={m.name}
              you={m.id === team.data.you}
              sub={m.email}
              badges={<Badge tone={m.role === 'owner' ? 'brand' : 'neutral'}>{m.role === 'owner' ? 'Owner' : 'Developer'}</Badge>}
              seen={m.status === 'invited' ? 'Invited' : m.last_sign_in_at ? `Signed in ${whenIn(m.last_sign_in_at)}` : 'Never signed in'}
            />
          ))}
        </ul>
      )}
    </Card>
  )
}

/** Who can use a project, its roles, and the apps that sign people in to it. */
export function Access() {
  const { project, loading } = useScopedProject()
  const superAdmin = useSuperAdmin()
  const [inviting, setInviting] = useState(false)
  if (loading || !project || superAdmin === undefined) return <PageSkeleton />

  const issuer = typeof window === 'undefined' ? '' : window.location.origin
  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Sign-in and access"
        description={
          superAdmin
            ? `Who can use ${project.name}, what AI tools may do on its devices, and the apps that sign people in.`
            : `Who works on ${project.name}, what AI tools may do on its devices, and the apps people open with their Floor account.`
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {superAdmin ? <PeopleCard slug={project.slug} onInvite={() => setInviting(true)} /> : <TeamCard />}
          <AiToolsOnDevices slug={project.slug} name={project.name} />
          <ClientsCard slug={project.slug} host={project.hostnames[0]} />
        </div>
        <aside aria-label="About access" className="rail">
          <RailSection title="Who can open it" link={superAdmin ? undefined : { to: paths.team, label: 'Team' }}>
            <p className="m-0 text-muted-foreground">
              {superAdmin
                ? 'People with a role here, and Floor’s operators, who can open every project. They’re in Admin, People.'
                : 'Everyone in your team opens every one of its projects. Owners invite people, change roles, delete projects and change billing.'}
            </p>
          </RailSection>
          <RailSection title="On a device">
            <p className="m-0 mb-2 text-muted-foreground">
              The device&apos;s own program decides whether Floor Connect works on it at all, and as which user. With floor-agent, that&apos;s in{' '}
              <span className="font-mono text-[13px]">/etc/floor/agent.toml</span>:
            </p>
            <CopyBlock text={'[connect]\nenabled = true\nuser = "pi"'} label="the Floor Connect settings" />
          </RailSection>
          <RailSection title="Your users’ roles" link={{ to: paths.authRoles(project.slug), label: 'Roles' }}>
            <p className="m-0 text-muted-foreground">The roles people hold in your app, and what each may do, live in Auth.</p>
          </RailSection>
          <RailSection title="Keys for servers" link={{ to: paths.authKeys(project.slug), label: 'Keys and URLs' }}>
            <p className="m-0 text-muted-foreground">A server or a script that calls Floor&apos;s API has a key of its own, in Auth.</p>
          </RailSection>
          <RailSection title="Signing in with Floor">
            <p className="m-0 mb-2 text-muted-foreground">These apps use OpenID Connect. Discovery is at</p>
            <CopyBlock text={`${issuer}/.well-known/openid-configuration`} label="the discovery address" />
          </RailSection>
        </aside>
      </div>
      {superAdmin ? <InviteDialog open={inviting} onOpenChange={setInviting} /> : null}
    </div>
  )
}
