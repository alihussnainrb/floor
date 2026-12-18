// Early access (design: "Round 10 · Admin panel", Early access and one request): who asked from
// the landing page, approve or decline in a row, and a page per request with the checks to make
// before approving. The rail picks who can sign up.

import { CheckIcon, CircleCheckIcon, SearchIcon, TriangleAlertIcon, UsersIcon, XIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link, Navigate, useNavigate, useParams } from 'react-router'

import { ChoiceCard, Fact, Panel, PageWithRail, PersonChip, Rail, RailSection } from '@/components/admin/parts'
import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input, Label, Textarea } from '@/components/ui/input'
import { RadioGroup } from '@/components/ui/radio-group'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { type AccessRequest, type AccountsMode, errorMessage, type RequestStatus } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useAccessRequests, useAdminSummary, useDecideRequest, useEarlyAccessOn, useResendOnboardLink, useSetSignupMode, useUsers } from '@/lib/queries'
import { formatDate, formatDateTime, formatWhen } from '@/lib/utils'

const DEVICES: Record<AccessRequest['devices'], string> = {
  unknown: 'Not sure yet',
  under_100: 'Under 100',
  '100_500': '100 to 500',
  '500_2000': '500 to 2,000',
  over_2000: 'Over 2,000',
}

const MODES: { value: AccountsMode; label: string; about: string }[] = [
  { value: 'early_access', label: 'Early access', about: 'Anyone can ask. Nobody gets in until one of you approves.' },
  { value: 'closed', label: 'Closed', about: "The form says Floor isn't taking new people." },
  { value: 'open', label: 'Open', about: 'Everyone who asks is approved at once.' },
]

type Filter = RequestStatus | 'all'

/** "today 22:07", "3 Dec": `formatWhen` inside a sentence. */
const when = (iso: string) => formatWhen(iso).replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())

/** "3 days ago", "today": how long someone has waited, in words. */
function daysAgo(iso: string) {
  const days = Math.floor((Date.now() - Date.parse(iso)) / 86_400_000)
  return days < 1 ? 'today' : days === 1 ? 'yesterday' : `${days} days ago`
}

/** Only Floor's hosted service takes requests: a self-hosted Floor's people are the ones its super admins add. */
function HostedOnly({ children }: { children: React.ReactNode }) {
  const on = useEarlyAccessOn()
  if (on === false) return <Navigate to={paths.people} replace />
  return on ? children : null
}

export function EarlyAccess() {
  return (
    <HostedOnly>
      <Requests />
    </HostedOnly>
  )
}

export function AccessRequestPage() {
  return (
    <HostedOnly>
      <RequestPage />
    </HostedOnly>
  )
}

/** An approval this Floor couldn't email: its link, to send by hand. */
function Unsent({ name, link, onDone }: { name: string; link: string; onDone: () => void }) {
  return (
    <Card role="status" className="flex flex-col gap-2.5 p-4">
      <p className="m-0 text-heading">
        <strong className="font-medium">{name} is approved, but this Floor can't send email yet.</strong> Send them this link yourself; it works once, for 7
        days.
      </p>
      <CopyBlock text={link} label="onboarding link" />
      <div>
        <Button size="sm" variant="secondary" onClick={onDone}>
          Done
        </Button>
      </div>
    </Card>
  )
}

function StatusBadge({ r }: { r: AccessRequest }) {
  if (r.status === 'declined') return <Badge tone="neutral">Declined</Badge>
  if (r.status === 'waiting') return <Badge tone="warning">Waiting</Badge>
  if (r.team) return <Badge tone="success">In a team</Badge>
  if (r.onboarded) return <Badge tone="info">Signed in, no team yet</Badge>
  return <Badge tone="info">Link not used yet</Badge>
}

function Requests() {
  const navigate = useNavigate()
  const [filter, setFilter] = useState<Filter>('waiting')
  const [query, setQuery] = useState('')
  const [unsent, setUnsent] = useState<{ name: string; link: string } | null>(null)
  const list = useAccessRequests(filter)
  const decide = useDecideRequest()
  const data = list.data
  const q = query.trim().toLowerCase()
  const rows = (data?.requests ?? []).filter((r) => !q || r.name.toLowerCase().includes(q) || r.email.includes(q) || r.company.toLowerCase().includes(q))
  // Waiting requests come oldest first: whoever has waited longest is on top.
  const oldest = filter === 'waiting' ? data?.requests[0] : undefined

  const approve = (r: AccessRequest) =>
    decide.mutate(
      { id: r.id, approve: true, note: '' },
      {
        onSuccess: (a) => {
          if (a.emailed) toast.success(`${r.name} approved`, `The email went to ${r.email}.`)
          else if (a.link) setUnsent({ name: r.name, link: a.link })
        },
        onError: (e) => toast.error('Not approved', errorMessage(e)),
      },
    )
  const decline = (r: AccessRequest) =>
    decide.mutate(
      { id: r.id, approve: false },
      {
        onSuccess: () => toast.success(`${r.name} declined`, 'Nothing was sent.'),
        onError: (e) => toast.error('Not declined', errorMessage(e)),
      },
    )

  return (
    <>
      <PageHeader
        title="Early access"
        description={
          data
            ? `${data.waiting} waiting${oldest ? `; the oldest asked ${daysAgo(oldest.created_at)}` : ''}. ${data.approved} approved, ${data.declined} declined.`
            : 'People who asked for a Floor account from the landing page.'
        }
      />
      <PageWithRail rail={<EarlyRail mode={data?.mode} />}>
        {unsent ? <Unsent {...unsent} onDone={() => setUnsent(null)} /> : null}
        <Card className="gap-0 overflow-hidden p-0">
          <div className="flex flex-wrap items-center gap-3 border-b border-divider px-4 py-2.5">
            <ToggleGroup type="single" variant="segment" size="sm" value={filter} onValueChange={(v) => v && setFilter(v as Filter)} aria-label="Show">
              <ToggleGroupItem value="waiting">Waiting</ToggleGroupItem>
              <ToggleGroupItem value="approved">Approved</ToggleGroupItem>
              <ToggleGroupItem value="declined">Declined</ToggleGroupItem>
              <ToggleGroupItem value="all">All</ToggleGroupItem>
            </ToggleGroup>
            <span className="relative min-w-0 flex-[1_1_240px] sm:max-w-[340px]">
              <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" />
              <Input
                aria-label="Search requests"
                type="search"
                placeholder="Search name, email or company"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                className="h-8 pl-9"
              />
            </span>
            <span className="ml-auto text-[13px] text-muted-foreground">{filter === 'waiting' ? 'Oldest first' : 'Latest first'}</span>
          </div>
          {list.error ? (
            <p className="m-0 p-4 text-destructive">{errorMessage(list.error)}</p>
          ) : list.isPending ? (
            <p className="m-0 p-4 text-muted-foreground">Loading requests…</p>
          ) : rows.length === 0 ? (
            <p className="m-0 p-4 text-muted-foreground">{q ? 'No requests match.' : filter === 'waiting' ? 'Nobody is waiting.' : 'None yet.'}</p>
          ) : (
            <Table stackBelow={720}>
              <TableHeader>
                <TableRow>
                  <TableHead>Person</TableHead>
                  <TableHead className="whitespace-nowrap">Company and devices</TableHead>
                  <TableHead>Building</TableHead>
                  <TableHead>Asked</TableHead>
                  <TableHead>
                    <span className="sr-only">{filter === 'waiting' ? 'Approve or decline' : 'Status'}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((r) => (
                  <TableRow key={r.id} className="cursor-pointer" onClick={() => navigate(paths.accessRequest(r.id))}>
                    <TableCell>
                      <span className="flex min-w-0 items-center gap-3">
                        <PersonChip name={r.name} />
                        <span className="flex min-w-0 flex-col">
                          <Link
                            to={paths.accessRequest(r.id)}
                            className="truncate text-heading no-underline hover:underline"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {r.name}
                          </Link>
                          <span className="truncate text-[12.5px] text-muted-foreground">{r.email}</span>
                        </span>
                      </span>
                    </TableCell>
                    <TableCell className="whitespace-nowrap">
                      <span className="flex flex-col">
                        <span className="font-medium text-heading">{r.company || 'Just me'}</span>
                        <span className="text-[12.5px] text-muted-foreground">{DEVICES[r.devices]}</span>
                      </span>
                    </TableCell>
                    <TableCell className="w-full max-w-[200px]">
                      <span className="block truncate text-muted-foreground" title={r.building}>
                        {r.building}
                      </span>
                    </TableCell>
                    <TableCell className="whitespace-nowrap text-muted-foreground">{formatWhen(r.created_at).replace(/ \d\d:\d\d$/, '')}</TableCell>
                    <TableCell className="text-right whitespace-nowrap" onClick={(e) => e.stopPropagation()}>
                      {r.status === 'waiting' ? (
                        <span className="inline-flex items-center gap-1">
                          <Button size="sm" variant="secondary" disabled={decide.isPending} onClick={() => approve(r)}>
                            <CheckIcon aria-hidden="true" />
                            Approve
                          </Button>
                          <Button size="icon" variant="ghost" aria-label={`Decline ${r.name}`} disabled={decide.isPending} onClick={() => decline(r)}>
                            <XIcon aria-hidden="true" />
                          </Button>
                        </span>
                      ) : (
                        <StatusBadge r={r} />
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          {filter === 'waiting' && rows.length > 0 ? (
            <p className="m-0 border-t border-divider px-4 py-3 text-[13px] text-muted-foreground">
              Approving emails them a link to make their team. It works for 7 days.
            </p>
          ) : null}
        </Card>
      </PageWithRail>
    </>
  )
}

/** Who can sign up, and the last 30 days in four numbers. */
function EarlyRail({ mode }: { mode: AccountsMode | undefined }) {
  const set = useSetSignupMode()
  const summary = useAdminSummary(true)
  const approved = useAccessRequests('approved')
  const ea = summary.data?.early_access
  const teams = (approved.data?.requests ?? []).filter((r) => r.team).length
  return (
    <Rail label="Sign-ups">
      <RailSection title="Who can sign up">
        {mode ? (
          <RadioGroup
            aria-label="Who can sign up"
            value={mode}
            disabled={set.isPending}
            className="flex flex-col gap-2"
            // The choice saves as soon as it is picked: the assistant asks first.
            data-agent-confirm="Changes who can get a Floor account"
            onValueChange={(v) =>
              set.mutate(v as AccountsMode, {
                onSuccess: () => toast.success(`Sign-ups: ${MODES.find((m) => m.value === v)?.label}`),
                onError: (e) => toast.error('Not changed', errorMessage(e)),
              })
            }
          >
            {MODES.map((m) => (
              <ChoiceCard key={m.value} value={m.value} label={m.label} about={m.about} />
            ))}
          </RadioGroup>
        ) : (
          <p className="m-0 text-muted-foreground">…</p>
        )}
      </RailSection>
      <RailSection title="Last 30 days">
        <Fact label="Asked">{ea?.asked_30d ?? '…'}</Fact>
        <Fact label="Approved">{ea?.approved_30d ?? '…'}</Fact>
        <Fact label="Made a team (all time)">{approved.data ? teams : '…'}</Fact>
      </RailSection>
      <RailSection title="The approval email">
        <p className="m-0 text-[13px] text-muted-foreground">If email isn't set up, you get the link to send yourself.</p>
      </RailSection>
    </Rail>
  )
}

interface Check {
  key: string
  icon: typeof CircleCheckIcon
  tone: 'ok' | 'team' | 'warn'
  title: string
  sub: React.ReactNode
}

const checkChip: Record<Check['tone'], string> = {
  ok: 'bg-success-bg text-success',
  team: 'bg-info-bg text-info',
  warn: 'bg-warning-bg text-warning',
}

/** What to look at before approving: an account on the email, a team from the same company. */
function useChecks(r: AccessRequest | undefined): Check[] {
  const users = useUsers(!!r)
  const summary = useAdminSummary(!!r)
  if (!r) return []
  const out: Check[] = []
  const email = r.email.toLowerCase()
  const existing = (users.data ?? []).find((u) => u.email.toLowerCase() === email)
  if (existing) {
    out.push({
      key: 'account',
      icon: TriangleAlertIcon,
      tone: 'warn',
      title: 'A Floor account already uses this email',
      sub: (
        <>
          <Link to={paths.person(existing.id)}>{existing.name || existing.email}</Link>
          {existing.org ? `, in ${existing.org.name}` : ', in no team'}.
        </>
      ),
    })
  } else if (users.data) {
    out.push({ key: 'account', icon: CircleCheckIcon, tone: 'ok', title: 'No Floor account uses this email', sub: `${r.email} is new.` })
  }
  // A team whose owner shares the email's domain (not a mail provider everyone uses).
  const domain = email.split('@')[1] ?? ''
  const common = /^(gmail|googlemail|outlook|hotmail|live|yahoo|icloud|me|proton|protonmail|aol|gmx|yandex|zoho)\./.test(domain)
  const team = !common && domain ? summary.data?.teams.find((t) => t.owner?.toLowerCase().endsWith(`@${domain}`)) : undefined
  if (team) {
    out.push({
      key: 'team',
      icon: UsersIcon,
      tone: 'team',
      title: `${team.name} is already on Floor`,
      sub: (
        <>
          {team.owner} owns it. {r.name.split(/\s+/)[0]} may belong there: its owner can invite them from the team's page instead of a second team.
        </>
      ),
    })
  }
  if (r.devices === '500_2000' || r.devices === 'over_2000') {
    out.push({
      key: 'size',
      icon: TriangleAlertIcon,
      tone: 'warn',
      title: 'A big fleet',
      sub: `${DEVICES[r.devices]} devices in the first year. Check the machine has room on Resources.`,
    })
  }
  return out
}

function RequestPage() {
  const { id = '' } = useParams()
  const list = useAccessRequests('all')
  const decide = useDecideRequest()
  const resend = useResendOnboardLink()
  const [note, setNote] = useState('')
  const [unsent, setUnsent] = useState<string | null>(null)
  const r = list.data?.requests.find((x) => x.id === id)
  usePaneCrumb(r?.name)
  const checks = useChecks(r)

  if (list.isPending) return <p className="m-0 text-muted-foreground">Loading the request…</p>
  if (list.error) return <p className="m-0 text-destructive">{errorMessage(list.error)}</p>
  if (!r)
    return (
      <>
        <PageHeader title="No such request" description="It may have been removed." />
        <p className="m-0">
          <Link to={paths.earlyAccess}>Back to early access</Link>
        </p>
      </>
    )

  const first = r.name.split(/\s+/)[0]
  const approve = () =>
    decide.mutate(
      { id: r.id, approve: true, note },
      {
        onSuccess: (a) => {
          if (a.emailed) toast.success(`${r.name} approved`, `The email went to ${r.email}.`)
          else if (a.link) setUnsent(a.link)
        },
        onError: (e) => toast.error('Not approved', errorMessage(e)),
      },
    )
  const decline = () =>
    decide.mutate(
      { id: r.id, approve: false },
      {
        onSuccess: () => toast.success(`${r.name} declined`, 'Nothing was sent.'),
        onError: (e) => toast.error('Not declined', errorMessage(e)),
      },
    )
  const waitingDays = Math.floor((Date.now() - Date.parse(r.created_at)) / 86_400_000)

  return (
    <>
      <PageHeader
        title={r.name}
        description={`${r.email} · asked ${when(r.created_at)} from the landing page`}
        actions={
          r.status === 'waiting' ? (
            <>
              <Button variant="secondary" disabled={decide.isPending} onClick={decline}>
                <XIcon aria-hidden="true" />
                Decline
              </Button>
              <Button disabled={decide.isPending} onClick={approve}>
                <CheckIcon aria-hidden="true" />
                {decide.isPending ? 'Approving…' : 'Approve'}
              </Button>
            </>
          ) : r.status === 'approved' && !r.onboarded && r.user_id ? (
            <Button
              variant="secondary"
              disabled={resend.isPending}
              onClick={() =>
                resend.mutate(r.id, {
                  onSuccess: (a) => {
                    if (a.emailed) toast.success('A new link is on its way', `To ${r.email}. The old one no longer works.`)
                    else if (a.link) setUnsent(a.link)
                  },
                  onError: (e) => toast.error('No new link', errorMessage(e)),
                })
              }
            >
              Send a new link
            </Button>
          ) : null
        }
      />
      <PageWithRail
        rail={
          <Rail label="The request">
            <RailSection title="Request">
              <Fact label="Status">
                <StatusBadge r={r} />
              </Fact>
              <Fact label="Asked">{formatDateTime(r.created_at)}</Fact>
              {r.status === 'waiting' ? (
                <Fact label="Waiting for">{waitingDays < 1 ? 'Less than a day' : `${waitingDays} ${waitingDays === 1 ? 'day' : 'days'}`}</Fact>
              ) : r.decided_by ? (
                <Fact label={r.status === 'approved' ? 'Approved by' : 'Declined by'}>
                  {r.decided_by}
                  {r.decided_at ? `, ${formatDate(r.decided_at)}` : ''}
                </Fact>
              ) : null}
              {r.team ? <Fact label="Team">{r.team}</Fact> : null}
            </RailSection>
            {r.status !== 'declined' ? (
              <RailSection title="After you approve">
                <ol className="m-0 flex list-none flex-col gap-3.5 p-0">
                  {[
                    ['Approved', r.decided_by ? `By ${r.decided_by}` : 'By you', r.status === 'approved'],
                    ['Email with the link', 'Sent at once', r.status === 'approved'],
                    ['Opened the link', 'Within 7 days', r.onboarded],
                    ['In a team', r.team ?? 'One they make', !!r.team],
                  ].map(([label, sub, done]) => (
                    <li key={label as string} className="flex gap-3">
                      <span
                        aria-hidden="true"
                        className="mt-[7px] size-2 shrink-0 rounded-full"
                        style={{ background: done ? 'var(--success)' : 'var(--faint)' }}
                      />
                      <span className="flex flex-col">
                        <span className="text-foreground">
                          {label}
                          {done ? <span className="sr-only">, done</span> : null}
                        </span>
                        <span className="text-[12.5px] text-muted-foreground">{sub}</span>
                      </span>
                    </li>
                  ))}
                </ol>
              </RailSection>
            ) : null}
          </Rail>
        }
      >
        {unsent ? <Unsent name={r.name} link={unsent} onDone={() => setUnsent(null)} /> : null}
        <Panel id="rq-told" title="What they told us">
          <dl className="m-0 grid grid-cols-[max-content_1fr] gap-x-10 gap-y-3 px-4 py-4">
            <dt className="text-muted-foreground">Company</dt>
            <dd className="m-0 text-foreground">{r.company || 'Just me'}</dd>
            <dt className="text-muted-foreground">Devices</dt>
            <dd className="m-0 text-foreground">{DEVICES[r.devices]}</dd>
            {r.heard ? (
              <>
                <dt className="text-muted-foreground">Heard from</dt>
                <dd className="m-0 text-foreground">{r.heard}</dd>
              </>
            ) : null}
          </dl>
          <div className="border-t border-divider px-4 py-4">
            <h3 className="m-0 text-[12.5px] font-normal text-muted-foreground">What they're building</h3>
            <p className="m-0 mt-2 whitespace-pre-line text-pretty text-foreground">{r.building}</p>
          </div>
        </Panel>
        {r.status === 'waiting' ? (
          <>
            <Panel id="rq-checks" title="Before you approve">
              {checks.length === 0 ? (
                <p className="m-0 px-4 py-4 text-muted-foreground">Checking…</p>
              ) : (
                <ul className="m-0 list-none p-0">
                  {checks.map((c) => {
                    const Icon = c.icon
                    return (
                      <li key={c.key} className="flex items-start gap-3 border-divider px-4 py-3.5 [&:not(:last-child)]:border-b">
                        <span aria-hidden="true" className={`flex size-8 shrink-0 items-center justify-center rounded-lg ${checkChip[c.tone]}`}>
                          <Icon className="size-4" />
                        </span>
                        <span className="flex min-w-0 flex-col gap-0.5">
                          <span className="font-medium text-heading">{c.title}</span>
                          <span className="text-[13px] text-muted-foreground">{c.sub}</span>
                        </span>
                      </li>
                    )
                  })}
                </ul>
              )}
            </Panel>
            <Panel id="rq-approve" title="The approval email">
              <div className="flex flex-col gap-1.5 px-4 py-4">
                <Label htmlFor="rq-note">
                  Note in the email <span className="font-normal text-muted-foreground">(optional)</span>
                </Label>
                <Textarea
                  id="rq-note"
                  value={note}
                  maxLength={1000}
                  onChange={(e) => setNote(e.target.value)}
                  placeholder={`Hi ${first}, …`}
                  className="min-h-24 font-sans text-[14px]"
                />
                <p className="m-0 text-[13px] text-muted-foreground">
                  Floor emails {r.email} a link that works for 7 days. It takes {first} through signing in, a team name and a first project.
                </p>
              </div>
            </Panel>
          </>
        ) : null}
      </PageWithRail>
    </>
  )
}
