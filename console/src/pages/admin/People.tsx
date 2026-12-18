// People (design: "Round 10 · Admin panel", People): everyone with a Floor account in one table,
// four numbers above it, and how they got in on the rail. A row opens the person's page.

import { SearchIcon, UserPlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { Fact, PageWithRail, PersonChip, Rail, RailSection, Stat, Stats } from '@/components/admin/parts'
import { InviteDialog } from '@/components/identity/InviteDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type User } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAdminSummary, useUsers } from '@/lib/queries'
import { formatAgo, formatDate } from '@/lib/utils'

const PAGE = 25

type Status = 'all' | 'active' | 'invited' | 'disabled' | 'admins'

function role(u: User) {
  if (u.team_role === 'owner') return 'Owner'
  if (u.team_role === 'developer') return 'Developer'
  return null
}

function StatusBadge({ u }: { u: User }) {
  if (u.status === 'disabled') return <Badge tone="neutral">Suspended</Badge>
  if (u.status === 'invited') return <Badge tone="info">{u.customer ? 'Link not used' : 'Invited'}</Badge>
  return <Badge tone="success">Active</Badge>
}

/** Latest active first; people who never signed in last, newest of them first. */
function byActivity(a: User, b: User) {
  const x = a.last_sign_in_at ?? ''
  const y = b.last_sign_in_at ?? ''
  if (x !== y) return x < y ? 1 : -1
  return a.created_at < b.created_at ? 1 : -1
}

export function People() {
  const navigate = useNavigate()
  const users = useUsers()
  const summary = useAdminSummary(true)
  const [inviting, setInviting] = useState(false)
  const [query, setQuery] = useState('')
  const [team, setTeam] = useState('')
  const [status, setStatus] = useState<Status>('all')
  const [page, setPage] = useState(0)

  const all = [...(users.data ?? [])].sort(byActivity)
  const q = query.trim().toLowerCase()
  const rows = all.filter(
    (u) =>
      (!q || u.name.toLowerCase().includes(q) || u.email.toLowerCase().includes(q)) &&
      (!team || (team === '-' ? !u.org : u.org?.slug === team)) &&
      (status === 'all' || (status === 'admins' ? u.operator : u.status === status)),
  )
  const pages = Math.max(1, Math.ceil(rows.length / PAGE))
  const at = Math.min(page, pages - 1)
  const shown = rows.slice(at * PAGE, at * PAGE + PAGE)
  const teams = [...new Map(all.filter((u) => u.org).map((u) => [u.org!.slug, u.org!.name])).entries()].sort((a, b) => a[1].localeCompare(b[1]))

  const week = Date.now() - 7 * 86_400_000
  const active = all.filter((u) => u.last_sign_in_at && Date.parse(u.last_sign_in_at) >= week).length
  const passkeys = all.filter((u) => u.passkeys > 0).length
  const suspended = all.filter((u) => u.status === 'disabled').length
  const p = summary.data?.people

  return (
    <>
      <PageHeader
        title="People"
        description="Everyone with a Floor account: customers in their teams, and Floor's super admins."
        actions={
          <Button onClick={() => setInviting(true)}>
            <UserPlusIcon aria-hidden="true" />
            Add a person
          </Button>
        }
      />
      <PageWithRail
        rail={
          <Rail label="How they joined">
            <RailSection title="Who they are">
              <Fact label="In a team">{users.data ? all.filter((u) => u.org).length : '…'}</Fact>
              <Fact label="In no team yet">{users.data ? all.filter((u) => !u.org && !u.operator).length : '…'}</Fact>
              <Fact label="Super admins">{users.data ? all.filter((u) => u.operator).length : '…'}</Fact>
            </RailSection>
            <RailSection title="How they joined">
              <Fact label="From early access">{summary.data ? summary.data.early_access.approved : '…'}</Fact>
              <Fact label="Haven't signed in yet">{users.data ? all.filter((u) => u.status === 'invited').length : '…'}</Fact>
            </RailSection>
          </Rail>
        }
      >
        <Stats label="People in numbers">
          <Stat label="People" value={users.data ? all.length : '…'} foot={p ? `+${p.new_30d} in the last 30 days` : undefined} />
          <Stat
            label="Active this week"
            value={users.data ? active : '…'}
            foot={all.length ? `${Math.round((100 * active) / all.length)}% of everyone` : undefined}
          />
          <Stat
            label="Passkeys"
            value={users.data ? passkeys : '…'}
            foot={all.length ? `${Math.round((100 * passkeys) / all.length)}% sign in with one` : undefined}
          />
          <Stat label="Suspended" value={users.data ? suspended : '…'} foot={suspended ? 'Open one to let them back' : 'Nobody'} />
        </Stats>
        <Card aria-label="Everyone" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-2.5">
            <span className="relative min-w-0 flex-[1_1_220px] sm:max-w-[300px]">
              <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" />
              <Input
                aria-label="Search people"
                type="search"
                placeholder="Search name or email"
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value)
                  setPage(0)
                }}
                className="h-8 pl-9"
              />
            </span>
            <Select
              aria-label="Team"
              value={team}
              onValueChange={(v) => {
                setTeam(v)
                setPage(0)
              }}
              className="min-w-44"
              options={[
                { value: '', label: 'Every team' },
                { value: '-', label: 'In no team' },
                ...teams.map(([slug, name]) => ({ value: slug, label: name })),
              ]}
            />
            <Select
              aria-label="Status"
              value={status}
              onValueChange={(v) => {
                setStatus(v as Status)
                setPage(0)
              }}
              className="min-w-40"
              options={[
                { value: 'all', label: 'Every status' },
                { value: 'active', label: 'Active' },
                { value: 'invited', label: "Haven't signed in" },
                { value: 'disabled', label: 'Suspended' },
                { value: 'admins', label: 'Super admins' },
              ]}
            />
            <span className="ml-auto text-[13px] text-muted-foreground">{rows.length === 1 ? '1 person' : `${rows.length} people`}</span>
          </div>
          {users.error ? (
            <p className="m-0 px-4 py-4 text-destructive">{errorMessage(users.error)}</p>
          ) : users.isPending ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">Loading people…</p>
          ) : shown.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">Nobody matches.</p>
          ) : (
            <Table stackBelow={760}>
              <TableHeader>
                <TableRow>
                  <TableHead>Person</TableHead>
                  <TableHead>Team and role</TableHead>
                  <TableHead>Passkey</TableHead>
                  <TableHead>Joined</TableHead>
                  <TableHead>Last active</TableHead>
                  <TableHead>Status</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {shown.map((u) => (
                  <TableRow key={u.id} className="cursor-pointer" onClick={() => navigate(paths.person(u.id))}>
                    <TableCell>
                      <span className="flex min-w-0 items-center gap-3">
                        <PersonChip name={u.name} />
                        <span className="flex min-w-0 flex-col">
                          <Link to={paths.person(u.id)} className="truncate text-heading no-underline hover:underline" onClick={(e) => e.stopPropagation()}>
                            {u.name}
                          </Link>
                          <span className="truncate text-[12.5px] text-muted-foreground">{u.email}</span>
                        </span>
                      </span>
                    </TableCell>
                    <TableCell>
                      {u.org ? (
                        <span>
                          {u.org.name}
                          {role(u) ? <span className="text-muted-foreground"> · {role(u)}</span> : null}
                        </span>
                      ) : u.operator ? (
                        <span className="text-muted-foreground">Super admin</span>
                      ) : (
                        <span className="text-muted-foreground">No team yet</span>
                      )}
                    </TableCell>
                    <TableCell>{u.passkeys > 0 ? <Badge tone="success">On</Badge> : <span className="text-muted-foreground">Off</span>}</TableCell>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{formatDate(u.created_at)}</TableCell>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{u.last_sign_in_at ? formatAgo(u.last_sign_in_at) : 'Not yet'}</TableCell>
                    <TableCell>
                      <StatusBadge u={u} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          {rows.length > 0 ? (
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
              <span className="text-[13px] text-muted-foreground">
                {shown.length} of {rows.length}, latest active first
              </span>
              {pages > 1 ? (
                <span className="flex gap-2">
                  <Button size="sm" variant="secondary" disabled={at === 0} onClick={() => setPage(at - 1)}>
                    Previous
                  </Button>
                  <Button size="sm" variant="secondary" disabled={at >= pages - 1} onClick={() => setPage(at + 1)}>
                    Next
                  </Button>
                </span>
              ) : null}
            </div>
          ) : null}
        </Card>
      </PageWithRail>
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}
