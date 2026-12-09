import type * as React from 'react'
import { useState } from 'react'
import { Link, Navigate } from 'react-router'

import { CopyBlock } from '@/components/CopyBlock'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input, Label, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { type AccessRequest, errorMessage, type RequestStatus, type AccountsMode } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAccessRequests, useDecideRequest, useEarlyAccessOn, useResendOnboardLink, useSetSignupMode } from '@/lib/queries'
import { cn, formatDate, formatWhen, initials } from '@/lib/utils'

const DEVICES: Record<AccessRequest['devices'], string> = {
  unknown: 'Not sure yet',
  under_100: 'Under 100',
  '100_500': '100 to 500',
  '500_2000': '500 to 2,000',
  over_2000: 'Over 2,000',
}

const MODES: { value: AccountsMode; label: string; about: string }[] = [
  {
    value: 'early_access',
    label: 'Early access, approved by a super admin',
    about: 'Anyone can ask from the landing page. Nobody gets an account until a super admin approves them.',
  },
  { value: 'closed', label: 'Closed', about: "The form says Floor isn't taking new people. Nothing is saved." },
  { value: 'open', label: 'Open', about: 'Anyone who asks is approved straight away and gets the onboarding email.' },
]

type Filter = RequestStatus | 'all'

/** "asked today 22:07", "asked 3 Dec": `formatWhen` inside a sentence. */
const asked = (iso: string) => `asked ${formatWhen(iso).replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())}`

export function EarlyAccess() {
  const on = useEarlyAccessOn()
  // Floor's own hosted service only: a self-hosted Floor's people are the ones its super admins add.
  if (on === false) return <Navigate to={paths.people} replace />
  return on ? <Requests /> : null
}

function Requests() {
  const [filter, setFilter] = useState<Filter>('waiting')
  const [query, setQuery] = useState('')
  // An approval this Floor couldn't email: its link, to send by hand. Kept here, since the
  // request leaves the Waiting list once it's approved.
  const [unsent, setUnsent] = useState<{ name: string; link: string } | null>(null)
  const list = useAccessRequests(filter)
  const data = list.data
  const q = query.trim().toLowerCase()
  const rows = (data?.requests ?? []).filter(
    (r) =>
      !q ||
      r.name.toLowerCase().includes(q) ||
      r.email.includes(q) ||
      r.company.toLowerCase().includes(q),
  )
  // Waiting requests come oldest first: whoever has waited longest is on top.
  const oldest = filter === 'waiting' ? data?.requests[0] : undefined

  return (
    <>
      <PageHeader
        title="Early access"
        description={
          data ? (
            <>
              {data.waiting} waiting
              {oldest ? `; the oldest ${asked(oldest.created_at)}` : ''}. {data.approved} approved,{' '}
              {data.declined} declined.
            </>
          ) : (
            'People who asked for a Floor account from the landing page.'
          )
        }
        actions={
          <>
            <label htmlFor="ea-search" className="sr-only">
              Search requests
            </label>
            <Input
              id="ea-search"
              type="search"
              placeholder="Search name, email or company"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              className="w-[300px] max-w-full"
            />
          </>
        }
      />

      {data ? <SignupModeCard mode={data.mode} /> : null}

      {unsent ? (
        <div role="status" className="flex flex-col gap-2.5 rounded-[14px] border border-warning-border bg-warning-bg p-4">
          <p className="m-0 text-heading">
            <strong className="font-medium">{unsent.name} is approved, but this Floor can't send email yet.</strong> Send
            them this link yourself; it works once, for 7 days.
          </p>
          <CopyBlock text={unsent.link} label="onboarding link" />
          <div>
            <Button size="sm" variant="secondary" onClick={() => setUnsent(null)}>
              Done
            </Button>
          </div>
        </div>
      ) : null}

      <div role="group" aria-label="Show" className="flex flex-wrap gap-2">
        {(
          [
            ['waiting', 'Waiting', data?.waiting],
            ['approved', 'Approved', data?.approved],
            ['declined', 'Declined', data?.declined],
            ['all', 'All', data ? data.waiting + data.approved + data.declined : undefined],
          ] as const
        ).map(([id, label, n]) => (
          <button
            key={id}
            type="button"
            aria-pressed={filter === id}
            onClick={() => setFilter(id)}
            className={cn(
              'inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-full border px-3.5 text-[14px] font-medium',
              filter === id
                ? 'border-accent-border bg-accent text-accent-foreground'
                : 'border-border bg-white text-subtle hover:text-heading',
            )}
          >
            {label}
            {n !== undefined ? <span className="font-normal text-muted-foreground">{n}</span> : null}
          </button>
        ))}
      </div>

      <Card className="overflow-hidden">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-divider px-5 py-3.5">
          <h2 className="m-0 text-base font-medium">
            {filter === 'waiting'
              ? 'Waiting, oldest first'
              : filter === 'all'
                ? 'Every request: waiting first, then the latest decisions'
                : `${filter[0].toUpperCase()}${filter.slice(1)}, latest first`}
          </h2>
          {filter === 'waiting' ? (
            <span className="text-[14px] text-muted-foreground">Approving sends the email right away</span>
          ) : null}
        </div>
        {list.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(list.error)}</p>
        ) : list.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading requests…</p>
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-subtle">
            {q ? 'No requests match.' : filter === 'waiting' ? 'Nobody is waiting.' : 'None yet.'}
          </p>
        ) : (
          <ul className="m-0 list-none p-0">
            {rows.map((r) => (
              <RequestRow key={r.id} r={r} onUnsent={(link) => setUnsent({ name: r.name, link })} />
            ))}
          </ul>
        )}
      </Card>
    </>
  )
}

function SignupModeCard({ mode }: { mode: AccountsMode }) {
  const set = useSetSignupMode()
  const current = MODES.find((m) => m.value === mode) ?? MODES[0]
  return (
    <Card
      className="flex flex-row flex-wrap items-center justify-between gap-4 px-5 py-4"
      // The choice saves as soon as it is picked: the assistant asks first.
      data-agent-confirm="Changes who can get a Floor account"
    >
      <div className="min-w-0 flex-[1_1_360px]">
        <h2 className="m-0 text-base font-medium">New accounts</h2>
        <p className="m-0 mt-1 text-subtle">{current.about}</p>
      </div>
      <Select
        aria-label="Who can get an account"
        value={mode}
        disabled={set.isPending}
        className="min-w-72"
        onValueChange={(v) =>
          set.mutate(v as AccountsMode, {
            onSuccess: () => toast.success(`New accounts: ${MODES.find((m) => m.value === v)?.label}`),
            onError: (e) => toast.error('Not changed', errorMessage(e)),
          })
        }
        options={MODES.map((m) => ({ value: m.value, label: m.label }))}
      />
    </Card>
  )
}

function RequestRow({ r, onUnsent }: { r: AccessRequest; onUnsent: (link: string) => void }) {
  const decide = useDecideRequest()
  const resend = useResendOnboardLink()
  const [approving, setApproving] = useState(false)
  const [note, setNote] = useState('')
  const first = r.name.split(/\s+/)[0]

  const approve = () =>
    decide.mutate(
      { id: r.id, approve: true, note },
      {
        onSuccess: (a) => {
          setApproving(false)
          if (a.emailed) toast.success(`${r.name} approved`, `The email went to ${r.email}.`)
          else if (a.link) onUnsent(a.link)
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

  return (
    <li className="border-b border-divider px-5 py-4 last:border-b-0">
      <div className="flex flex-wrap items-start gap-3.5">
        <span
          aria-hidden="true"
          className="flex size-10 shrink-0 items-center justify-center rounded-full bg-accent text-[14px] font-medium text-accent-foreground"
        >
          {initials(r.name)}
        </span>
        <div className="min-w-0 flex-[1_1_320px]">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[15px] font-medium text-heading">{r.name}</span>
            <StatusBadge r={r} />
          </div>
          <div className="text-[14px] break-words text-muted-foreground">
            {r.email}
            {r.company ? ` · ${r.company}` : ''} · {asked(r.created_at)}
          </div>
        </div>
        {r.status === 'waiting' && !approving ? (
          <div className="flex gap-2">
            <Button size="sm" onClick={() => setApproving(true)}>
              Approve
            </Button>
            <Button size="sm" variant="secondary" disabled={decide.isPending} onClick={decline}>
              Decline
            </Button>
          </div>
        ) : null}
        {r.status === 'approved' && !r.onboarded && r.user_id ? (
          <Button
            size="sm"
            variant="secondary"
            disabled={resend.isPending}
            onClick={() =>
              resend.mutate(r.id, {
                onSuccess: (a) => {
                  if (a.emailed) toast.success('A new link is on its way', `To ${r.email}. The old one no longer works.`)
                  else if (a.link) onUnsent(a.link)
                },
                onError: (e) => toast.error('No new link', errorMessage(e)),
              })
            }
          >
            Send a new link
          </Button>
        ) : null}
      </div>

      <div className="mt-3 flex flex-col gap-3 sm:pl-[54px]">
        <p className="m-0 max-w-[760px] whitespace-pre-line text-pretty text-heading">{r.building}</p>
        <dl className="m-0 flex flex-wrap gap-x-8 gap-y-2 text-[14px]">
          <Fact term="Devices, first year">{DEVICES[r.devices]}</Fact>
          {r.heard ? <Fact term="Heard about Floor">{r.heard}</Fact> : null}
          {r.decided_by ? (
            <Fact term={r.status === 'approved' ? 'Approved by' : 'Declined by'}>
              {r.decided_by}
              {r.decided_at ? `, ${formatDate(r.decided_at)}` : ''}
            </Fact>
          ) : null}
          {r.team ? (
            <Fact term="Team">
              <Link to={paths.orgs} className="text-primary">
                {r.team}
              </Link>
            </Fact>
          ) : null}
        </dl>

        {approving ? (
          <div className="flex max-w-[640px] flex-col gap-3 rounded-[14px] border border-border bg-muted/50 p-4">
            <div>
              <h3 className="m-0 text-[15px] font-medium text-heading">Approve {r.name}?</h3>
              <p className="m-0 mt-1 text-subtle">
                Floor emails {r.email} a link that works for 7 days. It takes {first} to onboarding: how
                to sign in, a team name and a first project. Nothing is made until they do.
              </p>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor={`ea-note-${r.id}`}>A line from you in the email (optional)</Label>
              <Textarea
                id={`ea-note-${r.id}`}
                value={note}
                maxLength={1000}
                onChange={(e) => setNote(e.target.value)}
                placeholder={`Hi ${first}, …`}
                className="min-h-20 font-sans text-[15px]"
              />
            </div>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" disabled={decide.isPending} onClick={approve}>
                {decide.isPending ? 'Approving…' : 'Approve and send the email'}
              </Button>
              <Button size="sm" variant="secondary" onClick={() => setApproving(false)}>
                Cancel
              </Button>
            </div>
          </div>
        ) : null}

      </div>
    </li>
  )
}

function StatusBadge({ r }: { r: AccessRequest }) {
  if (r.status === 'declined') return <Badge tone="neutral">Declined</Badge>
  if (r.status === 'waiting') return <Badge tone="warning">Waiting</Badge>
  if (r.team) return <Badge tone="success">Onboarded</Badge>
  if (r.onboarded) return <Badge tone="info">Signed in, no team yet</Badge>
  return <Badge tone="info">Approved, link not used yet</Badge>
}

function Fact({ term, children }: { term: string; children: React.ReactNode }) {
  return (
    <div>
      <dt className="text-muted-foreground">{term}</dt>
      <dd className="m-0 text-heading">{children}</dd>
    </div>
  )
}
