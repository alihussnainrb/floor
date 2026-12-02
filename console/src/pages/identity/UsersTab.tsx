import { useState } from 'react'
import { Link } from 'react-router'

import { NewOrgDialog } from '@/components/identity/NewOrgDialog'
import { OperatorChip, RoleChip } from '@/components/identity/RoleChip'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { errorMessage, type User } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useOrgs, useProjects, useUsers } from '@/lib/queries'
import { daysUntil, formatWhen } from '@/lib/utils'

export function UserStatusCell({ user }: { user: User }) {
  if (user.status === 'disabled') return <Badge tone="neutral">Disabled</Badge>
  if (user.status === 'invited') {
    if (!user.invite_expires_at) return <Badge tone="warning">Invite expired</Badge>
    const days = daysUntil(user.invite_expires_at)
    return (
      <Badge tone="info">
        Invited · expires {days <= 1 ? 'within a day' : `in ${days} days`}
      </Badge>
    )
  }
  return (
    <span className="text-subtle">
      {user.last_sign_in_at ? formatWhen(user.last_sign_in_at) : 'Never signed in'}
    </span>
  )
}

export function UsersTab({ onInvite }: { onInvite: () => void }) {
  const users = useUsers()
  const orgs = useOrgs()
  const projects = useProjects()
  const [query, setQuery] = useState('')
  const [org, setOrg] = useState('')
  const [project, setProject] = useState('')
  const [newOrg, setNewOrg] = useState(false)

  const all = users.data ?? []
  const q = query.trim().toLowerCase()
  const rows = all.filter(
    (u) =>
      (!q || u.name.toLowerCase().includes(q) || u.email.toLowerCase().includes(q)) &&
      (!org || u.org?.slug === org) &&
      (!project || u.roles.some((r) => r.project === project)),
  )

  return (
    <div className="flex flex-wrap items-start gap-4">
      <section aria-label="Users" className="flex min-w-0 flex-[999_1_640px] flex-col gap-3">
        <div className="flex flex-wrap gap-2.5">
          <label htmlFor="iu-search" className="sr-only">
            Search users
          </label>
          <Input
            id="iu-search"
            type="search"
            placeholder="Search name or email"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            className="max-w-[320px] flex-[1_1_240px]"
          />
          <Select
            aria-label="Organization"
            value={org}
            onValueChange={setOrg}
            className="min-w-48"
            options={[
              { value: '', label: 'All organizations' },
              ...(orgs.data ?? []).map((o) => ({ value: o.slug, label: o.name })),
            ]}
          />
          <Select
            aria-label="Project"
            value={project}
            onValueChange={setProject}
            className="min-w-44"
            options={[
              { value: '', label: 'All projects' },
              ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
            ]}
          />
        </div>

        <Card className="overflow-hidden">
          {users.error ? (
            <p className="m-0 p-5 text-destructive">{errorMessage(users.error)}</p>
          ) : users.isPending ? (
            <p className="m-0 p-5 text-muted-foreground">Loading users…</p>
          ) : all.length === 0 ? (
            <div className="flex flex-col items-start gap-3 p-5">
              <p className="m-0 text-subtle">
                No accounts yet. Invite yourself as a platform operator, then sign in with your
                email instead of the admin token.
              </p>
              <Button variant="secondary" size="sm" onClick={onInvite}>
                Invite the first user
              </Button>
            </div>
          ) : rows.length === 0 ? (
            <p className="m-0 p-5 text-subtle">No users match these filters.</p>
          ) : (
            <Table stackBelow={720} className="text-[14px]">
              <TableHeader>
                <tr>
                  <TableHead>User</TableHead>
                  <TableHead>Organization</TableHead>
                  <TableHead>Project roles</TableHead>
                  <TableHead>Last sign-in</TableHead>
                </tr>
              </TableHeader>
              <TableBody>
                {rows.map((u) => (
                  <TableRow key={u.id} className="hover:bg-[#FBFCFC]">
                    <TableCell className="py-3">
                      <Link
                        to={paths.person(u.id)}
                        className={
                          u.status === 'disabled'
                            ? 'text-[15px] font-medium text-subtle no-underline hover:text-primary'
                            : 'text-[15px] font-medium text-heading no-underline hover:text-primary'
                        }
                      >
                        {u.name}
                      </Link>
                      <div className="text-muted-foreground">{u.email}</div>
                    </TableCell>
                    <TableCell className="py-3">{u.org?.name ?? '—'}</TableCell>
                    <TableCell className="py-3">
                      {u.operator ? <OperatorChip /> : null}
                      {u.roles.map((r) => (
                        <Link
                          key={r.project}
                          to={paths.access(r.project)}
                          aria-label={`${r.project} ${r.role}: sign-in and access`}
                          className="no-underline hover:opacity-80"
                        >
                          <RoleChip project={r.project} role={r.role} />
                        </Link>
                      ))}
                      {!u.operator && u.roles.length === 0 ? (
                        <span className="text-muted-foreground">None</span>
                      ) : null}
                    </TableCell>
                    <TableCell className="py-3">
                      <UserStatusCell user={u} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
        {all.length > 0 ? (
          <div className="text-[14px] text-muted-foreground">
            Showing {rows.length} of {all.length} users
          </div>
        ) : null}
      </section>

      <Card aria-labelledby="iu-orgs" className="flex-[1_1_300px] gap-3 px-5 py-[18px]">
        <div className="flex items-center justify-between">
          <h2 id="iu-orgs" className="m-0 text-base font-medium">
            Organizations
          </h2>
          <Button variant="secondary" size="sm" onClick={() => setNewOrg(true)}>
            New
          </Button>
        </div>
        <ul className="m-0 flex list-none flex-col p-0">
          {orgs.data?.map((o) => (
            <li key={o.slug} className="border-b border-divider py-2.5 last:border-b-0">
              <button
                type="button"
                aria-pressed={org === o.slug}
                onClick={() => setOrg(org === o.slug ? '' : o.slug)}
                className={
                  org === o.slug
                    ? '-mx-2 w-[calc(100%+1rem)] cursor-pointer rounded-md bg-accent px-2 py-1 text-left ring-1 ring-accent-border'
                    : '-mx-2 w-[calc(100%+1rem)] cursor-pointer rounded-md px-2 py-1 text-left hover:bg-muted'
                }
              >
                <div className="font-medium text-heading">{o.name}</div>
                <div className="text-[14px] text-muted-foreground">
                  {o.users} user{o.users === 1 ? '' : 's'}
                  {o.projects.length ? ` · ${o.projects.join(', ')}` : ''}
                </div>
              </button>
            </li>
          ))}
        </ul>
        <Link to={paths.orgs} className="text-[14px] font-medium text-primary">
          Manage organizations
        </Link>
      </Card>
      <NewOrgDialog open={newOrg} onOpenChange={setNewOrg} />
    </div>
  )
}
