// Teams (design: "Round 10 · Admin panel", Teams and one team): every customer team with its
// totals, and a page per team with its projects by name and totals only, its people and its
// limits. Super admins don't browse inside a team's projects from here.

import { BanIcon, PencilIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { Fact, Panel, PageWithRail, PersonChip, Rail, RailSection, Stat, Stats, TeamTile } from '@/components/admin/parts'
import { ConfirmDialog } from '@/components/ConfirmDialog'
import { NewOrgDialog } from '@/components/identity/NewOrgDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input, Label } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { type AdminTeam, errorMessage, type TeamAppLimits } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { BillLines, day, money, periodText } from '@/components/billing/parts'
import { STATE } from '@/pages/admin/Billing'
import { useAdminSummary, useAdminTeamBilling, useOrgs, usePutTeamAppLimits, useTeamAppLimits, useUpdateOrg, useUsers } from '@/lib/queries'
import { formatAgo, formatBytes, formatDate } from '@/lib/utils'

const PAGE = 25

type Sort = 'devices' | 'kept' | 'people' | 'newest' | 'name'

const kept = (t: AdminTeam) => t.database_bytes + t.file_bytes

const SORTS: Record<Sort, (a: AdminTeam, b: AdminTeam) => number> = {
  devices: (a, b) => b.devices - a.devices || kept(b) - kept(a),
  kept: (a, b) => kept(b) - kept(a),
  people: (a, b) => b.people - a.people,
  newest: (a, b) => (b.created_at ?? '').localeCompare(a.created_at ?? ''),
  name: (a, b) => a.name.localeCompare(b.name),
}

function TeamStatus({ t }: { t: AdminTeam }) {
  if (t.slug === 'floor') return <Badge tone="neutral">Floor's team</Badge>
  if (t.status === 'suspended') return <Badge tone="danger">Suspended</Badge>
  if (t.projects.length === 0) return <Badge tone="info">No project yet</Badge>
  return <Badge tone="success">Active</Badge>
}

export function Teams() {
  const navigate = useNavigate()
  const summary = useAdminSummary(true)
  const [creating, setCreating] = useState(false)
  const [query, setQuery] = useState('')
  const [status, setStatus] = useState('all')
  const [sort, setSort] = useState<Sort>('devices')
  const [page, setPage] = useState(0)
  const d = summary.data
  const all = d?.teams ?? []
  const q = query.trim().toLowerCase()
  const rows = all
    .filter(
      (t) =>
        (!q || t.name.toLowerCase().includes(q) || t.slug.includes(q)) &&
        (status === 'all' || (status === 'empty' ? t.projects.length === 0 : t.status === status)),
    )
    .sort(SORTS[sort])
  const pages = Math.max(1, Math.ceil(rows.length / PAGE))
  const at = Math.min(page, pages - 1)
  const shown = rows.slice(at * PAGE, at * PAGE + PAGE)
  const monthStart = new Date()
  monthStart.setDate(1)
  monthStart.setHours(0, 0, 0, 0)
  const fresh = all.filter((t) => t.created_at && Date.parse(t.created_at) >= monthStart.getTime()).length
  const suspended = all.filter((t) => t.status === 'suspended').length
  const empty = all.filter((t) => t.projects.length === 0).length
  const devices = all.reduce((n, t) => n + t.devices, 0)

  return (
    <>
      <PageHeader
        title="Teams"
        description="Every customer team, with totals. Their projects stay theirs: you see names and totals, not what's inside."
        actions={
          <Button variant="secondary" onClick={() => setCreating(true)}>
            <PlusIcon aria-hidden="true" />
            New team
          </Button>
        }
      />
      <PageWithRail
        rail={
          <Rail label="What the states mean">
            <RailSection title="What the states mean">
              <Fact label="Active">Its people can sign in and its projects run.</Fact>
              <Fact label="No project yet">Made a team, hasn't made a project. Worth a hello.</Fact>
              <Fact label="Suspended">Stopped by a super admin: its people can't use the console. Its projects keep running and nothing is deleted.</Fact>
            </RailSection>
            {d && d.unowned.projects.length ? (
              <RailSection title="In no team">
                <p className="m-0 text-[13px] text-muted-foreground">
                  {d.unowned.projects.length} {d.unowned.projects.length === 1 ? 'project was' : 'projects were'} made before teams:{' '}
                  {d.unowned.projects.map((p) => p.name).join(', ')}.
                </p>
              </RailSection>
            ) : null}
          </Rail>
        }
      >
        <Stats label="Teams in numbers">
          <Stat label="Teams" value={d ? all.length : '…'} foot={d ? `${fresh} new this month` : undefined} tone={fresh ? 'success' : 'muted'} />
          <Stat label="Devices" value={d ? devices.toLocaleString() : '…'} foot={d ? `In ${all.filter((t) => t.devices > 0).length} teams` : undefined} />
          <Stat label="No project yet" value={d ? empty : '…'} foot="Made a team, nothing else" />
          <Stat label="Suspended" value={d ? suspended : '…'} foot={suspended ? 'Open one to let it back' : 'None'} tone={suspended ? 'danger' : 'muted'} />
        </Stats>
        <Card aria-label="Every team" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-2.5">
            <span className="relative min-w-0 flex-[1_1_220px] sm:max-w-[300px]">
              <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" />
              <Input
                aria-label="Search teams"
                type="search"
                placeholder="Search teams"
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value)
                  setPage(0)
                }}
                className="h-8 pl-9"
              />
            </span>
            <Select
              aria-label="Status"
              value={status}
              onValueChange={(v) => {
                setStatus(v)
                setPage(0)
              }}
              className="min-w-40"
              options={[
                { value: 'all', label: 'Every status' },
                { value: 'active', label: 'Active' },
                { value: 'empty', label: 'No project yet' },
                { value: 'suspended', label: 'Suspended' },
              ]}
            />
            <Select
              aria-label="Sort"
              value={sort}
              onValueChange={(v) => setSort(v as Sort)}
              className="ml-auto min-w-44"
              options={[
                { value: 'devices', label: 'Most devices first' },
                { value: 'kept', label: 'Most kept first' },
                { value: 'people', label: 'Most people first' },
                { value: 'newest', label: 'Newest first' },
                { value: 'name', label: 'By name' },
              ]}
            />
          </div>
          {summary.error ? (
            <p className="m-0 px-4 py-4 text-destructive">{errorMessage(summary.error)}</p>
          ) : !d ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">Loading teams…</p>
          ) : shown.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">No teams match.</p>
          ) : (
            <Table stackBelow={760}>
              <TableHeader>
                <TableRow>
                  <TableHead>Team</TableHead>
                  <TableHead className="text-right">People</TableHead>
                  <TableHead className="text-right">Projects</TableHead>
                  <TableHead className="text-right">Devices</TableHead>
                  <TableHead className="text-right">Kept</TableHead>
                  <TableHead>Last active</TableHead>
                  <TableHead>
                    <span className="sr-only">Status</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {shown.map((t) => (
                  <TableRow key={t.slug} className="cursor-pointer" onClick={() => navigate(paths.adminTeam(t.slug))}>
                    <TableCell>
                      <span className="flex min-w-0 items-center gap-3">
                        <TeamTile name={t.name} />
                        <span className="flex min-w-0 flex-col">
                          <Link
                            to={paths.adminTeam(t.slug)}
                            className="truncate text-heading no-underline hover:underline"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {t.name}
                          </Link>
                          <span className="truncate font-mono text-[12px] text-muted-foreground">{t.slug}</span>
                        </span>
                      </span>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{t.people}</TableCell>
                    <TableCell className="text-right tabular-nums">{t.projects.length}</TableCell>
                    <TableCell className="text-right tabular-nums">{t.devices.toLocaleString()}</TableCell>
                    <TableCell className="text-right whitespace-nowrap tabular-nums">{formatBytes(kept(t))}</TableCell>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{t.last_active_at ? formatAgo(t.last_active_at) : 'Not yet'}</TableCell>
                    <TableCell className="text-right">
                      <TeamStatus t={t} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          {rows.length > 0 ? (
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider px-4 py-2.5">
              <span className="text-[13px] text-muted-foreground">
                {shown.length} of {rows.length} {rows.length === 1 ? 'team' : 'teams'}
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
      <NewOrgDialog open={creating} onOpenChange={setCreating} />
    </>
  )
}

function Meter({ label, used, of, value }: { label: string; used: number; of: number; value: string }) {
  const pct = of > 0 ? Math.min(100, (100 * used) / of) : 0
  return (
    <div className="flex flex-col gap-2 border-divider px-4 py-3.5 [&:not(:last-child)]:border-b">
      <div className="flex items-baseline justify-between gap-3">
        <span className="text-foreground">{label}</span>
        <span className="text-[13px] text-muted-foreground tabular-nums">{value}</span>
      </div>
      <span
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={of}
        aria-valuenow={used}
        className="block h-1.5 overflow-hidden rounded-full bg-muted"
      >
        <span
          className="block h-full rounded-full"
          style={{ width: `${Math.max(used > 0 ? 2 : 0, pct)}%`, background: pct >= 80 ? 'var(--warning)' : 'var(--brand)' }}
        />
      </span>
    </div>
  )
}

/** The caps on what a team's apps take together, and a dialog to change them. */
function LimitsPanel({ slug }: { slug: string }) {
  const limits = useTeamAppLimits(slug)
  const [editing, setEditing] = useState(false)
  const l = limits.data
  return (
    <Panel
      id="tm-limits"
      title="Limits"
      sub={
        !l || !l.limits
          ? 'What its apps may take of the server together.'
          : l.custom
            ? 'Caps you set for this team, instead of floord’s defaults.'
            : 'floord’s defaults for every team. Change them for this one.'
      }
      right={
        l?.limits ? (
          <Button size="sm" variant="secondary" onClick={() => setEditing(true)}>
            <PencilIcon aria-hidden="true" />
            Change caps
          </Button>
        ) : null
      }
    >
      {limits.error ? (
        <p className="m-0 px-4 py-4 text-destructive">{errorMessage(limits.error)}</p>
      ) : !l ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">Loading…</p>
      ) : !l.limits ? (
        <p className="m-0 px-4 py-4 text-muted-foreground">Floor's own team has no limits.</p>
      ) : (
        <div>
          <Meter label="Apps running at once" used={l.usage.apps} of={l.limits.apps} value={`${l.usage.apps} of ${l.limits.apps}`} />
          <Meter
            label="Memory for apps"
            used={l.usage.memory_mb}
            of={l.limits.memory_mb}
            value={`${formatBytes(l.usage.memory_mb * 1024 ** 2)} of ${formatBytes(l.limits.memory_mb * 1024 ** 2)}`}
          />
          <Meter
            label="CPU for apps"
            used={l.usage.cpu}
            of={l.limits.cpu}
            value={`${l.usage.cpu} of ${l.limits.cpu} ${l.limits.cpu === 1 ? 'core' : 'cores'}`}
          />
        </div>
      )}
      {l?.limits ? <CapsDialog key={String(editing)} slug={slug} limits={l} open={editing} onOpenChange={setEditing} /> : null}
    </Panel>
  )
}

function CapsDialog({ slug, limits, open, onOpenChange }: { slug: string; limits: TeamAppLimits; open: boolean; onOpenChange: (o: boolean) => void }) {
  const put = usePutTeamAppLimits(slug)
  const now = limits.limits!
  const [apps, setApps] = useState(String(now.apps))
  const [memory, setMemory] = useState(String(now.memory_mb))
  const [cpu, setCpu] = useState(String(now.cpu))
  const save = (reset: boolean) =>
    put.mutate(reset ? { apps: null, memory_mb: null, cpu: null } : { apps: Number(apps), memory_mb: Number(memory), cpu: Number(cpu) }, {
      onSuccess: () => {
        toast.success(reset ? 'Back to the defaults' : 'Caps changed')
        onOpenChange(false)
      },
      onError: (e) => toast.error('Not changed', errorMessage(e)),
    })
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Caps for this team's apps</DialogTitle>
        </DialogHeader>
        <p className="m-0 text-[14px] text-muted-foreground">
          Together, over every project and environment. A deploy that would go past a cap is refused; apps already running keep running.
        </p>
        <div className="grid grid-cols-3 gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cap-apps">Apps</Label>
            <Input id="cap-apps" type="number" min={0} value={apps} onChange={(e) => setApps(e.target.value)} />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cap-mem">Memory, MB</Label>
            <Input id="cap-mem" type="number" min={0} step={128} value={memory} onChange={(e) => setMemory(e.target.value)} />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="cap-cpu">CPU, cores</Label>
            <Input id="cap-cpu" type="number" min={0} step={0.5} value={cpu} onChange={(e) => setCpu(e.target.value)} />
          </div>
        </div>
        <DialogFooter>
          {limits.custom ? (
            <Button variant="ghost" className="mr-auto" disabled={put.isPending} onClick={() => save(true)}>
              Use the defaults
            </Button>
          ) : null}
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button disabled={put.isPending} onClick={() => save(false)}>
            {put.isPending ? 'Saving…' : 'Save caps'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** This period's bill for the team, its card and limit: what Paddle and the meters say. */
function BillPanel({ slug }: { slug: string }) {
  const bill = useAdminTeamBilling(slug)
  const b = bill.data
  if (bill.error) return null
  const st = b ? STATE[b.state] : null
  return (
    <Panel
      id="tm-bill"
      title="This period's bill"
      sub={b ? (b.plan === 'paid' ? `${periodText(b)}, charged on ${day(b.period_end)}` : `On Free: no bill. ${periodText(b)}.`) : 'Loading…'}
      right={st ? <Badge tone={st.tone}>{st.label}</Badge> : null}
    >
      {b ? (
        <>
          <BillLines lines={b.bill.lines} paid={b.plan === 'paid'} costs={b.plan === 'paid'} />
          <div className="flex flex-wrap justify-between gap-x-8 gap-y-1 border-t border-divider px-4 py-3 text-[13.5px]">
            <span className="text-muted-foreground">
              {b.plan === 'paid'
                ? `${money(b.bill.base_cents)} base + ${money(b.bill.usage_cents)} usage${b.spend_limit_cents !== null ? `, ${b.percent}% of a ${money(b.spend_limit_cents, true)} limit` : ', no limit'}`
                : 'Free caps apply.'}
              {b.card ? ` · ${b.card.brand ?? 'Card'} ending ${b.card.last4} in Paddle` : ''}
            </span>
            {b.plan === 'paid' ? <span className="font-medium text-heading tabular-nums">{money(b.bill.total_cents)} so far</span> : null}
          </div>
        </>
      ) : null}
    </Panel>
  )
}

export function TeamPage() {
  const { slug = '' } = useParams()
  const summary = useAdminSummary(true)
  const orgs = useOrgs()
  const users = useUsers()
  const update = useUpdateOrg()
  const [suspending, setSuspending] = useState(false)
  const t = summary.data?.teams.find((x) => x.slug === slug)
  usePaneCrumb(t?.name)
  const org = orgs.data?.find((o) => o.slug === slug)
  const people = (users.data ?? []).filter((u) => u.org?.slug === slug).sort((a, b) => (a.team_role === 'owner' ? 0 : 1) - (b.team_role === 'owner' ? 0 : 1))
  const owners = people.filter((u) => u.team_role === 'owner').length

  if (summary.isPending) return <p className="m-0 text-muted-foreground">Loading the team…</p>
  if (summary.error) return <p className="m-0 text-destructive">{errorMessage(summary.error)}</p>
  if (!t)
    return (
      <>
        <PageHeader title="No such team" description="It may have been deleted." />
        <p className="m-0">
          <Link to={paths.orgs}>Back to teams</Link>
        </p>
      </>
    )

  const owner = people.find((u) => u.team_role === 'owner')
  return (
    <>
      <PageHeader
        title={t.name}
        leading={<TeamTile name={t.name} size={36} />}
        description={
          <span className="flex flex-wrap items-center gap-2">
            {t.created_at ? `Since ${formatDate(t.created_at)}` : null}
            {owner ? ` · owner ${owner.name}` : ''}
            {org?.approved_by ? ` · let in by ${org.approved_by}` : ''}
            <TeamStatus t={t} />
          </span>
        }
        actions={
          t.slug === 'floor' ? null : t.status === 'suspended' ? (
            <Button
              variant="secondary"
              disabled={update.isPending}
              onClick={() => update.mutate({ slug, status: 'active' }, { onSuccess: () => toast.success(`${t.name} is back`) })}
            >
              End suspension
            </Button>
          ) : (
            <Button variant="danger-outline" onClick={() => setSuspending(true)}>
              <BanIcon aria-hidden="true" />
              Suspend
            </Button>
          )
        }
      />
      <PageWithRail
        rail={
          <Rail label="The team">
            <RailSection title="People" link={{ to: paths.people, label: 'Everyone' }}>
              {people.length === 0 ? (
                <p className="m-0 text-muted-foreground">Nobody yet.</p>
              ) : (
                <ul className="m-0 flex list-none flex-col gap-3 p-0">
                  {people.slice(0, 6).map((u) => (
                    <li key={u.id} className="flex items-center gap-3">
                      <PersonChip name={u.name} />
                      <span className="flex min-w-0 flex-col">
                        <Link to={paths.person(u.id)} className="truncate text-foreground no-underline hover:underline">
                          {u.name}
                        </Link>
                        <span className="text-[12.5px] text-muted-foreground">{u.team_role === 'owner' ? 'Owner' : 'Developer'}</span>
                      </span>
                    </li>
                  ))}
                  {people.length > 6 ? <li className="text-[13px] text-muted-foreground">{people.length - 6} more</li> : null}
                </ul>
              )}
            </RailSection>
            <RailSection title="Support">
              <p className="m-0 text-[13px] text-muted-foreground">
                You see the team's projects by name and totals. To look inside one, its owners have to let you in.
              </p>
            </RailSection>
          </Rail>
        }
      >
        <Stats label={`${t.name} in numbers`}>
          <Stat
            label="Projects"
            value={t.projects.length}
            foot={t.projects.length ? `${t.projects.filter((p) => p.last_deploy_at).length} deployed` : 'None yet'}
          />
          <Stat
            label="People"
            value={t.people}
            foot={`${owners} ${owners === 1 ? 'owner' : 'owners'}, ${people.length - owners} ${people.length - owners === 1 ? 'developer' : 'developers'}`}
          />
          <Stat label="Devices" value={t.devices.toLocaleString()} foot={`${t.devices_online.toLocaleString()} online now`} />
          <Stat label="Kept" value={formatBytes(kept(t))} foot={`${formatBytes(t.database_bytes)} database · ${formatBytes(t.file_bytes)} files`} />
        </Stats>
        <Panel id="tm-projects" title="Projects" sub="Names and totals only. To look inside, the team has to let you in.">
          {t.projects.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">No projects yet.</p>
          ) : (
            <Table stackBelow={640}>
              <TableHeader>
                <TableRow>
                  <TableHead>Project</TableHead>
                  <TableHead className="text-right">Devices</TableHead>
                  <TableHead className="text-right">Database</TableHead>
                  <TableHead className="text-right">Files</TableHead>
                  <TableHead className="text-right">Last deploy</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {t.projects.map((p) => (
                  <TableRow key={p.slug}>
                    <TableCell>
                      <span className="flex flex-col">
                        <span className="text-heading">{p.name}</span>
                        <span className="font-mono text-[12px] text-muted-foreground">{p.slug}</span>
                      </span>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{p.devices ? p.devices.toLocaleString() : '—'}</TableCell>
                    <TableCell className="text-right tabular-nums">{formatBytes(p.database_bytes)}</TableCell>
                    <TableCell className="text-right tabular-nums">{formatBytes(p.file_bytes)}</TableCell>
                    <TableCell className="text-right whitespace-nowrap text-muted-foreground">
                      {p.last_deploy_at ? formatAgo(p.last_deploy_at) : 'Never'}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Panel>
        <BillPanel slug={slug} />
        <LimitsPanel slug={slug} />
      </PageWithRail>
      <ConfirmDialog
        open={suspending}
        onOpenChange={setSuspending}
        title={`Suspend ${t.name}?`}
        description="Its people can't use the console until you end the suspension. Its projects, devices and apps keep running, and nothing is deleted."
        confirmLabel="Suspend team"
        onConfirm={() => update.mutateAsync({ slug, status: 'suspended' })}
      />
    </>
  )
}
